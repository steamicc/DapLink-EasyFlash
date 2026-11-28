use std::{
    cmp::Ordering,
    fs,
    future::Future,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use async_io::Timer;

use iced::{
    alignment::Horizontal,
    futures::{
        channel::mpsc::{self, Sender},
        SinkExt,
    },
    stream::channel,
    widget::{button, center, column, container, opaque, pick_list, row, stack, text},
    Element, Length, Task, Theme,
};
use super::form::{form, form_row};

/// Fits "Wireless Stack", the longest label of this tab.
const LABEL_WIDTH: f32 = 120.0;
use serde::{Deserialize, Serialize};
use serialport::{SerialPort, SerialPortType};

use crate::{
    dirs,
    fus_upgrade::{poll_serial_line, run_upgrade, UpgradeGoal, UpgradeIo},
    log_entries::{LogEntries, LogType},
    open_ocd_task,
    operator_tool::{LineBuffer, OperatorVersionResult},
    stackfile_config::{
        expected_stack_version, fus_action, fus_config, fus_recheck, fus_version_string,
        wireless_stack_config, FusAction, FusRecheck, WirelessStackFile, BUNDLED_FUS_VERSION,
    },
};

use super::{
    log_widget::LogWidget,
    messages::{Message, TabWsMessage},
};

const DELETE_CMD: &[u8] = "DELETE\n".as_bytes();
const STATUS_CMD: &[u8] = "STATUS\n".as_bytes();
const VERSION_CMD: &[u8] = "VERSION\n".as_bytes();

/// Spawn a background task that produces `TabWsMessage`s. Wraps the
/// `Task::run(channel(...), …)` boilerplate around an async closure so call
/// sites stay terse. Done as a macro because `iced::stream::channel` takes an
/// `impl AsyncFnOnce` and the future-Send constraint can't be expressed
/// cleanly through a generic wrapper function.
macro_rules! message_runner {
    ($f:expr) => {
        Task::run(channel(16, $f), Message::WirelessStack)
    };
}

#[derive(Debug, Default, Clone)]
pub enum FwStep {
    #[default]
    Ready,
    StartProcess,
    StepFlashOperator,
    StepUpgradeFUS,
    StepFlashFUS(String),
    StepDeleteFW,
    StepFlashFW,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SerialPortInfo {
    port: String,
    product: Option<String>,
}

const MAX_FUS_UPGRADE_ATTEMPTS: u32 = 3;

/// How long VERSION is read again, after the FUS is idle, until it reports
/// the new FUS or wireless stack (its table is refreshed when CPU2 boots).
const VERSION_RECHECK_WINDOW: Duration = Duration::from_secs(30);
/// Pause between two VERSION reads in that window.
const VERSION_RECHECK_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Serialize, Deserialize)]
pub struct TabWirelessStack {
    fw_selected: WirelessStackFile,
    #[serde(skip)]
    serial_available_port: Vec<SerialPortInfo>,
    #[serde(skip)]
    serial_selected: Option<SerialPortInfo>,
    #[serde(skip)]
    log: LogWidget,
    #[serde(skip)]
    is_readonly: bool,
    #[serde(skip)]
    fus_upgrade_attempts: u32,
}

pub(crate) const ALL_STACK: [WirelessStackFile; 21] = [
    WirelessStackFile::BleHciAdvScan,
    WirelessStackFile::BleHciExt,
    WirelessStackFile::BleHci,
    WirelessStackFile::BleLld,
    WirelessStackFile::BleMac,
    WirelessStackFile::BleStackFullExt,
    WirelessStackFile::BleStackFull,
    WirelessStackFile::BleStackLight,
    WirelessStackFile::BleThreadDyn,
    WirelessStackFile::BleThreadSta,
    WirelessStackFile::BleZigbeeFfdDyn,
    WirelessStackFile::BleZigbeeFfdSta,
    WirelessStackFile::BleZigbeeRfdDyn,
    WirelessStackFile::BleZigbeeRfdSta,
    WirelessStackFile::Mac802154,
    WirelessStackFile::Phy802154,
    WirelessStackFile::ThreadFtd,
    WirelessStackFile::ThreadMtd,
    WirelessStackFile::ThreadRcp,
    WirelessStackFile::ZigbeeFfd,
    WirelessStackFile::ZigbeeRfd,
];

impl TabWirelessStack {
    /// True while an operation that should not be interrupted is running.
    /// Used by `MainWindow` to suppress window-close requests so neither
    /// the OpenOCD child nor an in-flight FUS upgrade gets cut mid-action.
    pub fn is_busy(&self) -> bool {
        self.is_readonly
    }

    pub fn view(&self) -> Element<Message> {
        let grid_fields = form(vec![
            form_row(
                "Wireless Stack",
                LABEL_WIDTH,
                pick_list(&ALL_STACK[..], Some(&self.fw_selected), |x| {
                    Message::WirelessStack(TabWsMessage::StackSelected(x))
                })
                .width(Length::Fill),
            ),
            form_row(
                "Serial port",
                LABEL_WIDTH,
                row![
                    pick_list(
                        &self.serial_available_port[..],
                        self.serial_selected.as_ref(),
                        |x| Message::WirelessStack(TabWsMessage::SerialSelected(x))
                    )
                    .width(Length::Fill),
                    button(text("Refresh"))
                        .on_press(Message::WirelessStack(TabWsMessage::SerialRefresh)),
                ]
                .spacing(8),
            ),
        ]);

        let start_button = button(
            text("Start 🚀")
                .shaping(text::Shaping::Advanced)
                .width(Length::Fill)
                .align_x(Horizontal::Center),
        )
        .on_press(Message::WirelessStack(TabWsMessage::StepChange(
            FwStep::StartProcess,
        )))
        .width(Length::Fill);

        let log = container(self.log.view())
            .height(Length::Fill)
            .width(Length::Fill)
            .padding(8);

        let main_col = column![grid_fields, start_button].padding(8).spacing(16);

        let layout = if self.is_readonly {
            column![
                stack![
                    main_col,
                    opaque(center(text("")).style(|theme: &Theme| {
                        let mut bg = theme.palette().background;
                        bg.a = 0.8;
                        container::Style {
                            background: Some(bg.into()),
                            ..container::Style::default()
                        }
                    }))
                ],
                log
            ]
        } else {
            column![main_col, log]
        };

        layout.into()
    }

    pub fn update(&mut self, message: TabWsMessage) -> Task<Message> {
        match message {
            TabWsMessage::StackSelected(file) => self.fw_selected = file,
            TabWsMessage::SerialSelected(serial) => self.serial_selected = Some(serial),
            TabWsMessage::SerialRefresh => {
                self.refresh_serial_ports();
            }
            TabWsMessage::StepChange(next_step) => {
                return match next_step {
                    FwStep::Ready => {
                        self.is_readonly = false;
                        Task::none()
                    }
                    FwStep::StartProcess => self.step_start_process(),
                    FwStep::StepFlashOperator => self.step_flash_operator(),
                    FwStep::StepUpgradeFUS => self.step_upgrade_fus(),
                    FwStep::StepFlashFUS(file) => self.step_flash_fus(file),
                    FwStep::StepDeleteFW => self.step_delete_fw(),
                    FwStep::StepFlashFW => self.step_flash_fw(),
                };
            }
            TabWsMessage::LogMessage(log) => self.log.push(log),
            TabWsMessage::LogMessages(entries) => self.log.from_log_entries(&entries),
        }

        Task::none()
    }

    fn step_start_process(&mut self) -> Task<Message> {
        if self.serial_selected.is_none() {
            self.log
                .push(LogType::Error("Please select a serial port".into()));

            return Task::none();
        }

        self.is_readonly = true;
        self.fus_upgrade_attempts = 0;
        self.log
            .push(LogType::Info("Start flashing...".to_string()));

        let serial = self.serial_selected.as_ref().unwrap().clone();
        message_runner!(async move |mut o| {
            match Self::test_serial_port(&serial.port) {
                Ok(_) => Self::send_step(&mut o, FwStep::StepFlashOperator).await,
                Err(e) => Self::error_handle(&mut o, e).await,
            };
        })
    }

    fn step_flash_operator(&mut self) -> Task<Message> {
        self.log.push(LogType::Info("Flash operator".to_string()));

        message_runner!(async move |mut o| {
            match open_ocd_task::flash_wb55("wb55_operator.hex", &mut o).await {
                Ok(result) => match result.code {
                    Some(0) => {
                        Self::send_logs(&mut o, result.log).await;
                        Self::send_step(&mut o, FwStep::StepUpgradeFUS).await;
                    }
                    Some(code) => {
                        Self::send_log(
                            &mut o,
                            LogType::Error(format!("Flash failed (exit code {code})")),
                        )
                        .await;
                        Self::send_step(&mut o, FwStep::Ready).await;
                    }
                    None => {
                        Self::send_log(
                            &mut o,
                            LogType::Error("Flash failed: OpenOCD terminated by signal".into()),
                        )
                        .await;
                        Self::send_step(&mut o, FwStep::Ready).await;
                    }
                },
                Err(e) => Self::error_handle(&mut o, e).await,
            }
        })
    }

    fn step_upgrade_fus(&mut self) -> Task<Message> {
        self.log.push(LogType::Info("FUS update".to_string()));

        let serial = self.serial_selected.as_ref().unwrap().clone();
        let after_fus_upgrade = self.fus_upgrade_attempts > 0;
        message_runner!(async move |mut o| {
            Timer::after(Duration::from_secs(1)).await;

            let mut port = match Self::open_port(&serial.port) {
                Ok(p) => p,
                Err(e) => {
                    Self::error_handle(&mut o, format!("Failed to open serial port. Error: {e}"))
                        .await;
                    return;
                }
            };

            if let Err(e) = Self::send_double_status(&mut port, &mut o).await {
                Self::error_handle(&mut o, e).await;
                return;
            }

            // Right after a FUS upgrade, the table can still show the old
            // FUS for a while: read VERSION again before flashing the FUS
            // once more (see `fus_recheck`).
            let window = if after_fus_upgrade {
                VERSION_RECHECK_WINDOW
            } else {
                Duration::ZERO
            };
            let start = Instant::now();
            let mut lines = LineBuffer::default();
            let mut waiting_logged = false;
            let version = loop {
                let reply = match Self::read_version(&mut port, &mut lines).await {
                    Ok(reply) => reply,
                    Err(e) => {
                        Self::error_handle(&mut o, e).await;
                        return;
                    }
                };
                match reply {
                    Some(v)
                        if fus_recheck(
                            v.fus_version,
                            after_fus_upgrade,
                            start.elapsed(),
                            window,
                        ) == FusRecheck::Decide =>
                    {
                        break v
                    }
                    Some(v) => {
                        if !waiting_logged {
                            Self::send_log(
                                &mut o,
                                LogType::Info(format!(
                                    "FUS reports v{} right after its upgrade: reading VERSION \
                                     again for up to {} s while the FUS refreshes its table.",
                                    fus_version_string(v.fus_version),
                                    window.as_secs()
                                )),
                            )
                            .await;
                            waiting_logged = true;
                        }
                    }
                    None if start.elapsed() >= window => {
                        Self::error_handle(&mut o, "No answer to VERSION.".into()).await;
                        return;
                    }
                    None => {}
                }
                Timer::after(VERSION_RECHECK_INTERVAL).await;
            };

            let fus_version = fus_version_string(version.fus_version);
            let action = fus_action(version.fus_version);

            if let Some(message) = action.abort_message(version.fus_version) {
                Self::send_log(&mut o, LogType::Error(message)).await;
                Self::send_step(&mut o, FwStep::Ready).await;
                return;
            }

            let fus = match action {
                FusAction::Upgrade(file) => {
                    Self::send_log(
                        &mut o,
                        LogType::Info(format!(
                            "FUS v{fus_version} must be upgraded (bundled FUS: v{BUNDLED_FUS_VERSION})."
                        )),
                    )
                    .await;
                    Some(fus_config(file))
                }
                _ => {
                    Self::send_log(
                        &mut o,
                        LogType::Info(format!("FUS v{fus_version} is up to date")),
                    )
                    .await;
                    None
                }
            };

            match fus {
                Some(file) => Self::send_step(&mut o, FwStep::StepFlashFUS(file.to_string())).await,
                None => Self::send_step(&mut o, FwStep::StepDeleteFW).await,
            };
        })
    }

    fn step_flash_fus(&mut self, file: String) -> Task<Message> {
        self.fus_upgrade_attempts += 1;
        if self.fus_upgrade_attempts > MAX_FUS_UPGRADE_ATTEMPTS {
            self.log.push(LogType::Error(format!(
                "FUS upgrade did not converge after {MAX_FUS_UPGRADE_ATTEMPTS} attempts. Aborting."
            )));
            self.is_readonly = false;
            return Task::none();
        }

        self.log.push(LogType::Info(format!(
            "Flash FUS (attempt {}/{})",
            self.fus_upgrade_attempts, MAX_FUS_UPGRADE_ATTEMPTS
        )));

        let serial = self.serial_selected.as_ref().unwrap().clone();
        message_runner!(async move |mut o| {
            if let Err(e) = Self::prepare_merged_hex(&file) {
                Self::error_handle(&mut o, e).await;
                return;
            }

            match open_ocd_task::flash_wb55("merge.hex", &mut o).await {
                Ok(result) => match result.code {
                    Some(0) => Self::send_logs(&mut o, result.log).await,
                    Some(code) => {
                        Self::send_log(
                            &mut o,
                            LogType::Error(format!("Flash failed (exit code {code})")),
                        )
                        .await;
                        Self::send_step(&mut o, FwStep::Ready).await;
                        return;
                    }
                    None => {
                        Self::send_log(
                            &mut o,
                            LogType::Error("Flash failed: OpenOCD terminated by signal".into()),
                        )
                        .await;
                        Self::send_step(&mut o, FwStep::Ready).await;
                        return;
                    }
                },
                Err(e) => {
                    Self::error_handle(&mut o, e).await;
                    return;
                }
            }

            Self::send_log(&mut o, LogType::Info("Send UPGRADE command".into())).await;
            match Self::fus_upgrade_cmd(&serial, &mut o, UpgradeGoal::Fus).await {
                Ok(_) => Self::send_step(&mut o, FwStep::StepUpgradeFUS).await,
                Err(e) => Self::error_handle(&mut o, e).await,
            }
        })
    }

    fn step_delete_fw(&mut self) -> Task<Message> {
        self.log
            .push(LogType::Info("Delete current wireless stack".to_string()));

        let serial = self.serial_selected.as_ref().unwrap().clone();
        message_runner!(async move |mut o| {
            let mut port = match Self::open_port(&serial.port) {
                Ok(port) => port,
                Err(e) => {
                    Self::send_log(
                        &mut o,
                        LogType::Error(format!("Failed to open serial port. Error: {e}")),
                    )
                    .await;
                    Self::send_step(&mut o, FwStep::Ready).await;
                    return;
                }
            };

            let mut success = false;
            for attempt in 0..3 {
                Timer::after(Duration::from_secs(1)).await;
                match Self::send_and_read_serial(&mut port, DELETE_CMD, None, None).await {
                    Ok(_) => {
                        success = true;
                        break;
                    }
                    Err(e) => {
                        Self::send_log(
                            &mut o,
                            LogType::Warning(format!(
                                "Delete attempt #{} failed. Error: {e}",
                                attempt + 1
                            )),
                        )
                        .await
                    }
                }
            }

            if !success {
                Self::send_log(
                    &mut o,
                    LogType::Error("Unable to send delete command.".to_string()),
                )
                .await;
                Self::send_step(&mut o, FwStep::Ready).await;
                return;
            }

            match Self::send_double_status(&mut port, &mut o).await {
                Ok(_) => Self::send_step(&mut o, FwStep::StepFlashFW).await,
                Err(e) => Self::error_handle(&mut o, e).await,
            };
        })
    }

    fn step_flash_fw(&mut self) -> Task<Message> {
        self.log
            .push(LogType::Info("Flash wireless stack".to_string()));

        let serial = self.serial_selected.as_ref().unwrap().clone();
        let fw = wireless_stack_config(self.fw_selected);
        let expected = expected_stack_version(self.fw_selected);
        message_runner!(async move |mut o| {
            if let Err(e) = Self::prepare_merged_hex(fw) {
                Self::error_handle(&mut o, e).await;
                return;
            }

            match open_ocd_task::flash_wb55("merge.hex", &mut o).await {
                Ok(result) => match result.code {
                    Some(0) => Self::send_logs(&mut o, result.log).await,
                    Some(code) => {
                        Self::send_log(
                            &mut o,
                            LogType::Error(format!("Flash failed (exit code {code})")),
                        )
                        .await;
                        Self::send_step(&mut o, FwStep::Ready).await;
                        return;
                    }
                    None => {
                        Self::send_log(
                            &mut o,
                            LogType::Error("Flash failed: OpenOCD terminated by signal".into()),
                        )
                        .await;
                        Self::send_step(&mut o, FwStep::Ready).await;
                        return;
                    }
                },
                Err(e) => {
                    Self::error_handle(&mut o, e).await;
                    return;
                }
            };

            Self::send_log(&mut o, LogType::Info("Send UPGRADE command".into())).await;
            // Succeeds once VERSION shows the expected stack running.
            match Self::fus_upgrade_cmd(&serial, &mut o, UpgradeGoal::Stack { expected }).await {
                Ok(version) => {
                    Self::send_log(
                        &mut o,
                        LogType::Info(format!("Wireless stack v{version} is now flashed !")),
                    )
                    .await;
                    Self::send_step(&mut o, FwStep::Ready).await;
                }
                Err(e) => Self::error_handle(&mut o, e).await,
            }
        })
    }


    fn merge_ws_hex(first: &Path, second: &Path, result: &Path) -> Result<(), String> {
        let mut result_file = fs::OpenOptions::new()
            .append(false)
            .write(true)
            .truncate(true)
            .create(true)
            .open(result)
            .map_err(|e| {
                format!(
                    "Failed to open 'result' path '{}'. Error: {e}",
                    result.to_str().unwrap_or("undefined")
                )
            })?;

        let mut first_file = fs::OpenOptions::new()
            .read(true)
            .write(false)
            .open(first)
            .map_err(|e| {
                format!(
                    "Failed to open 'first' path '{}'. Error: {e}",
                    first.to_str().unwrap_or("undefined")
                )
            })?;

        let mut second_file = fs::OpenOptions::new()
            .read(true)
            .write(false)
            .open(second)
            .map_err(|e| {
                format!(
                    "Failed to open 'second' path '{}'. Error: {e}",
                    second.to_str().unwrap_or("undefined")
                )
            })?;

        io::copy(&mut first_file, &mut result_file)
            .map_err(|e| format!("Failed to copy first file to result file. Error: {e}"))?;
        io::copy(&mut second_file, &mut result_file)
            .map_err(|e| format!("Failed to copy second file to result file. Error: {e}"))?;

        Ok(())
    }

    async fn send_logs(sender: &mut Sender<TabWsMessage>, logs: LogEntries) {
        let _ = sender.send(TabWsMessage::LogMessages(logs)).await;
    }

    async fn send_log(sender: &mut Sender<TabWsMessage>, log: LogType) {
        let _ = sender.send(TabWsMessage::LogMessage(log)).await;
    }

    async fn send_step(sender: &mut Sender<TabWsMessage>, step: FwStep) {
        let _ = sender.send(TabWsMessage::StepChange(step)).await;
    }

    async fn error_handle(sender: &mut Sender<TabWsMessage>, error: String) {
        Self::send_log(sender, LogType::Error(error)).await;
        Self::send_step(sender, FwStep::Ready).await;
    }

    fn path_ws_file(filename: &str) -> Result<PathBuf, String> {
        let mut path = dirs::get_wireless_stack_dir()?;
        path.push(filename);
        Ok(path)
    }

    /// Prepends `wb55_operator_no_end.hex` to the given firmware file in
    /// `<tmp>/merge.hex` so OpenOCD can flash both in one shot. The boundary
    /// works because the operator hex has no Intel HEX EOF record.
    fn prepare_merged_hex(target_filename: &str) -> Result<PathBuf, String> {
        let path_op = Self::path_ws_file("wb55_operator_no_end.hex")?;
        let path_target = Self::path_ws_file(target_filename)?;
        let mut path_result = dirs::get_tmp_dir()?;
        path_result.push("merge.hex");
        Self::merge_ws_hex(&path_op, &path_target, &path_result)?;
        Ok(path_result)
    }

    pub fn refresh_serial_ports(&mut self) {
        let ports = serialport::available_ports();

        self.serial_available_port.clear();
        self.serial_selected = None;

        if let Ok(ports) = ports {
            for p in ports {
                let mut port_helper = SerialPortInfo {
                    port: p.port_name,
                    product: None,
                };

                if let SerialPortType::UsbPort(type_port) = p.port_type {
                    if let Some(product) = type_port.product {
                        port_helper.product = Some(product);
                    }
                }

                self.serial_available_port.push(port_helper);
            }

            self.serial_available_port.sort_by(|a, b| {
                if a.product.is_none() && b.product.is_some() {
                    return Ordering::Greater;
                } else if a.product.is_some() && b.product.is_none() {
                    return Ordering::Less;
                } else {
                    a.port.cmp(&b.port)
                }
            });

            self.serial_selected = self.serial_available_port.first().cloned();
        }
    }

    fn open_port(port: &str) -> serialport::Result<Box<dyn SerialPort>> {
        serialport::new(port, 115_200)
            .data_bits(serialport::DataBits::Eight)
            .parity(serialport::Parity::None)
            .stop_bits(serialport::StopBits::One)
            .flow_control(serialport::FlowControl::None)
            .timeout(Duration::from_millis(10))
            .open()
    }

    fn test_serial_port(port: &str) -> Result<(), String> {
        match Self::open_port(port) {
            Ok(_) => Ok(()),
            Err(e) => {
                return Err(format!(
                    "Failed to open serial port \"{}\". Error: {}",
                    port, e
                ));
            }
        }
    }

    /// Sends data over serial, wait a certain amount of time (1 sec by default, if `wait_time` is `None`) and read data from serial.
    /// The number of bytes read is retruned.
    async fn send_and_read_serial(
        port: &mut Box<dyn SerialPort>,
        send_buf: &[u8],
        wait_time: Option<Duration>,
        timeout: Option<Duration>,
    ) -> Result<String, String> {
        if let Err(e) = port.write_all(send_buf) {
            return Err(format!("Serial write failed: {}", e.to_string()));
        }

        port.flush().map_err(|_| "Failed to flush serial.")?;

        let old_timeout = port.timeout();

        if let Some(ref t) = timeout {
            port.set_timeout(t.clone()).map_err(|x| x.to_string())?;
        }

        Timer::after(wait_time.unwrap_or(Duration::from_secs(1))).await;

        let read = Self::read_line(port, None);

        if timeout.is_some() {
            port.set_timeout(old_timeout).map_err(|x| x.to_string())?;
        }

        match read {
            Ok(string) => Ok(string),
            Err(e) => Err(format!("Failed to read data. Error: {}", e)),
        }
    }

    fn read_line(
        port: &mut Box<dyn SerialPort>,
        timeout: Option<Duration>,
    ) -> Result<String, String> {
        let old_timeout = port.timeout();

        if let Some(ref t) = timeout {
            port.set_timeout(t.clone()).map_err(|x| x.to_string())?;
        }

        let mut buf = [0];
        let mut result = String::new();

        while port
            .read(&mut buf)
            .map_err(|e| format!("Failed to read data. Error: {e}"))?
            > 0
        {
            let c = buf[0] as char;
            if c == '\n' {
                break;
            }

            result.push(c);
        }

        if timeout.is_some() {
            port.set_timeout(old_timeout).map_err(|x| x.to_string())?;
        }

        Ok(result)
    }

    fn parse_result<'a, T: serde::Deserialize<'a>>(result: &'a String) -> Result<T, String> {
        match serde_json::from_str(result) {
            Ok(obj) => Ok(obj),
            Err(e) => Err(format!("Failed to parse json. Error: {e}")),
        }
    }

    /// Sends STATUS twice. STM32WB's `SHCI_C2_FUS_GetState` (which the
    /// operator runs in response) swaps the CPU2 from the wireless stack
    /// to the FUS on the *first* call and only returns the real state on
    /// the *second*. We need both round-trips to succeed; the responses
    /// themselves are not used here.
    async fn send_double_status(
        port: &mut Box<dyn SerialPort>,
        o: &mut Sender<TabWsMessage>,
    ) -> Result<(), String> {
        for nb in 0..2 {
            let mut pass_success = false;
            for attempt in 0..3 {
                match Self::send_and_read_serial(port, STATUS_CMD, None, None).await {
                    Ok(_) => {
                        pass_success = true;
                        break;
                    }
                    Err(e) => {
                        Self::send_log(
                            o,
                            LogType::Warning(format!(
                                "STATUS #{}, attempt #{} failed (Error: {e}).",
                                nb + 1,
                                attempt + 1
                            )),
                        )
                        .await;
                    }
                }
            }

            if !pass_success {
                return Err("Unable to unlock FUS.".into());
            }
        }

        Ok(())
    }

    /// Sends UPGRADE and follows it without ever sending STATUS (see
    /// `fus_upgrade`).
    async fn fus_upgrade_cmd(
        port_info: &SerialPortInfo,
        sender: &mut Sender<TabWsMessage>,
        goal: UpgradeGoal,
    ) -> Result<String, String> {
        let port = Self::open_port(&port_info.port)
            .map_err(|e| format!("Failed to open serial port. Error: {e}"))?;

        Timer::after(Duration::from_secs(5)).await;

        let mut io = SerialUpgradeIo {
            port,
            lines: LineBuffer::default(),
            start: Instant::now(),
            sender,
        };
        run_upgrade(&mut io, goal).await
    }

    /// Sends VERSION once and waits up to 3 s for its answer. Answers to
    /// earlier STATUS commands may still be queued: lines that are not a
    /// VERSION answer are skipped. `None` when no answer came.
    async fn read_version(
        port: &mut Box<dyn SerialPort>,
        lines: &mut LineBuffer,
    ) -> Result<Option<OperatorVersionResult>, String> {
        port.write_all(VERSION_CMD)
            .map_err(|e| format!("Failed to write serial. Error: {e}"))?;
        port.flush()
            .map_err(|e| format!("Failed to flush serial. Error: {e}"))?;

        let sent = Instant::now();
        while sent.elapsed() < Duration::from_secs(3) {
            let Some(line) = poll_serial_line(port, lines)? else {
                Timer::after(Duration::from_millis(50)).await;
                continue;
            };
            if let Ok(version) = Self::parse_result::<OperatorVersionResult>(&line) {
                return Ok(Some(version));
            }
        }
        Ok(None)
    }
}

/// The serial port and the log of the tab, for `run_upgrade`.
struct SerialUpgradeIo<'a> {
    port: Box<dyn SerialPort>,
    lines: LineBuffer,
    start: Instant,
    sender: &'a mut Sender<TabWsMessage>,
}

impl UpgradeIo for SerialUpgradeIo<'_> {
    fn send(&mut self, cmd: &[u8]) -> Result<(), String> {
        self.port
            .write_all(cmd)
            .map_err(|e| format!("Failed to write serial. Error: {e}"))?;
        self.port
            .flush()
            .map_err(|e| format!("Failed to flush serial. Error: {e}"))
    }

    fn poll_line(&mut self) -> Result<Option<String>, String> {
        poll_serial_line(&mut self.port, &mut self.lines)
    }

    fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    async fn sleep(&mut self, duration: Duration) {
        Timer::after(duration).await;
    }

    async fn log(&mut self, entry: LogType) {
        let _ = self.sender.send(TabWsMessage::LogMessage(entry)).await;
    }
}

impl Default for TabWirelessStack {
    fn default() -> Self {
        Self {
            fw_selected: Default::default(),
            serial_available_port: Default::default(),
            serial_selected: Default::default(),
            log: Default::default(),
            is_readonly: false,
            fus_upgrade_attempts: 0,
        }
    }
}

impl std::fmt::Display for SerialPortInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(product) = self.product.as_ref() {
            f.write_str(&format!("{} - {}", &self.port, product))
        } else {
            f.write_str(&self.port)
        }
    }
}
