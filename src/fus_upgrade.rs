//! Follows an UPGRADE of the operator (wireless stack install or FUS
//! upgrade) without disturbing CPU2.
//!
//! What the STeaMi V1c showed (PR #40 hardware test, FUS 1.2.0, BLE HCI
//! Layer 1.20.0): the operator acknowledges UPGRADE (`status: 0`, the
//! `SHCI_Success` of `SHCI_C2_FUS_FwUpgrade`), then goes silent while the
//! FUS installs the stack, resets the board and **starts the new stack**,
//! all in less than 5 s. A STATUS sent at that point calls
//! `SHCI_C2_FUS_GetState`, which makes the running stack reboot CPU2 on the
//! FUS: the stack then stays stopped, even after a reset, until START.
//!
//! So, after UPGRADE:
//! 1. only read what the operator prints by itself (acknowledgement, the
//!    `Upgrade(status)` states of its own loop), until it is silent;
//! 2. then only send VERSION, which reads memory and does not switch CPU2:
//!    the stack is installed when VERSION shows it running (`fus_version`
//!    0) with the expected version;
//! 3. if CPU2 is still on the FUS at the end of the observation, with the
//!    expected stack installed, send START once and check again.
//!
//! STATUS is never sent after UPGRADE.

use std::time::Duration;

use crate::{
    log_entries::LogType,
    operator_tool::{
        fus_state, is_fus_failure_code, is_no_stack, operator_error_string, parse_copro_version,
        shci_cmd_status_string, upgrade_status_string, FusState, LineBuffer, OperatorResult,
        OperatorVersionResult, UPGRADE_ACK_COMMAND,
    },
    stackfile_config::{fus_action, fus_version_string, FusAction},
};

pub const UPGRADE_CMD: &[u8] = b"UPGRADE\n";
pub const VERSION_CMD: &[u8] = b"VERSION\n";
pub const START_CMD: &[u8] = b"START\n";

/// The operator prints a state every 100 ms while its loop runs. After this
/// much silence it has been reset by the FUS (or its loop has ended).
pub const SILENCE: Duration = Duration::from_secs(5);
/// How long VERSION is read, after the silence, before deciding on START.
pub const OBSERVE_WINDOW: Duration = Duration::from_secs(60);
/// How long VERSION is read after START.
pub const START_WINDOW: Duration = Duration::from_secs(30);
/// Pause between two VERSION reads.
pub const VERSION_INTERVAL: Duration = Duration::from_secs(2);
/// How long one VERSION waits for its answer.
pub const VERSION_ANSWER_WAIT: Duration = Duration::from_secs(3);
/// Upper bound of the whole follow-up, from UPGRADE.
pub const TOTAL_TIMEOUT: Duration = Duration::from_secs(300);
/// Pause between two reads of an empty serial port.
const POLL_PAUSE: Duration = Duration::from_millis(50);

/// What the UPGRADE installs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeGoal {
    /// A wireless stack whose major.minor is known (from its image).
    Stack { expected: (u32, u32) },
    /// A FUS.
    Fus,
}

/// What a VERSION answer says about CPU2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionSeen {
    /// The wireless stack runs (`fus_version` 0). `copro_fw_version`, from
    /// `SHCI_GetWirelessFwInfo`, is its version (`None` if 0.0.0 or
    /// unreadable).
    StackRunning {
        version: Option<(u32, u32)>,
        text: String,
    },
    /// The FUS runs. `ws_version` is the installed stack (`is_no_stack`
    /// if none).
    Fus { fus_version: u32, ws_version: u32 },
}

pub fn classify_version(v: &OperatorVersionResult) -> VersionSeen {
    if v.fus_version == 0 || v.table_valid == Some(0) {
        let version = parse_copro_version(&v.copro_fw_version).filter(|&(a, b)| (a, b) != (0, 0));
        VersionSeen::StackRunning {
            version,
            text: v.copro_fw_version.trim().to_string(),
        }
    } else {
        VersionSeen::Fus {
            fus_version: v.fus_version,
            ws_version: v.ws_version,
        }
    }
}

fn major_minor(version: u32) -> (u32, u32) {
    ((version >> 24) & 0xFF, (version >> 16) & 0xFF)
}

/// `Some(text)` when the VERSION answer shows the goal reached.
/// `previous` is the VERSION answer read just before, if any.
pub fn goal_reached(
    goal: UpgradeGoal,
    seen: &VersionSeen,
    previous: Option<&VersionSeen>,
) -> Option<String> {
    match (goal, seen) {
        (UpgradeGoal::Stack { expected }, VersionSeen::StackRunning { version, text })
            if *version == Some(expected) =>
        {
            Some(text.clone())
        }
        (UpgradeGoal::Stack { .. }, _) => None,
        // CPU2 cannot run a stack while the FUS works: the FUS is done. Its
        // version is read again by the next step (STATUS + VERSION, as
        // before any install). Right after a reset, before CPU2 fills its
        // table, VERSION can read zeros (fus_version 0, "0.0.0"): require a
        // real stack version, read twice in a row.
        (UpgradeGoal::Fus, VersionSeen::StackRunning { version, text })
            if version.is_some() && previous == Some(seen) =>
        {
            Some(format!("wireless stack v{text} runs, the FUS is done"))
        }
        (UpgradeGoal::Fus, VersionSeen::StackRunning { .. }) => None,
        (UpgradeGoal::Fus, VersionSeen::Fus { fus_version, .. }) => {
            match fus_action(*fus_version) {
                FusAction::Upgrade(_) | FusAction::Unsupported => None,
                FusAction::UpToDate | FusAction::Newer => {
                    Some(format!("FUS v{}", fus_version_string(*fus_version)))
                }
            }
        }
    }
}

/// End of the observation without the goal reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndDecision {
    /// The FUS reports the expected stack installed but not started.
    SendStart,
    Fail(String),
}

pub fn end_of_observation(goal: UpgradeGoal, last: Option<&VersionSeen>) -> EndDecision {
    let expected = match goal {
        UpgradeGoal::Stack { expected } => expected,
        UpgradeGoal::Fus => {
            return EndDecision::Fail(match last {
                Some(VersionSeen::Fus { fus_version, .. }) => format!(
                    "The FUS still reports v{} after the upgrade: the FUS upgrade could not be \
                     confirmed. Do not unplug the board: wait one minute, then start again.",
                    fus_version_string(*fus_version)
                ),
                _ => "No answer to VERSION after the FUS upgrade: it could not be confirmed. \
                      Do not unplug the board: wait one minute, then start again."
                    .to_string(),
            })
        }
    };

    match last {
        Some(VersionSeen::Fus { ws_version, .. })
            if !is_no_stack(*ws_version) && major_minor(*ws_version) == expected =>
        {
            EndDecision::SendStart
        }
        Some(VersionSeen::Fus { ws_version, .. }) if is_no_stack(*ws_version) => EndDecision::Fail(
            "The FUS reports no wireless stack after the install: the install has failed. \
             Start again."
                .to_string(),
        ),
        Some(VersionSeen::Fus { ws_version, .. }) => EndDecision::Fail(format!(
            "The FUS reports wireless stack v{} (0x{ws_version:08X}), expected v{}.{}.x: \
             the install could not be confirmed. Start again.",
            fus_version_string(*ws_version),
            expected.0,
            expected.1
        )),
        Some(VersionSeen::StackRunning { text, .. }) => EndDecision::Fail(format!(
            "A wireless stack v{text} runs, expected v{}.{}.x: the install could not be \
             confirmed. Start again.",
            expected.0, expected.1
        )),
        None => EndDecision::Fail(
            "No answer to VERSION after the install: the installed stack could not be checked. \
             Power-cycle the board, then check the wireless stack (for example BLE)."
                .to_string(),
        ),
    }
}

/// Reads the lines the operator prints by itself after UPGRADE. The error
/// byte only means something when the state is 0xFF (`shci.h`; `shci.c`
/// copies it from an uninitialised buffer otherwise), and 0xFF is also the
/// stack's `SHCI_FUS_CMD_NOT_SUPPORTED`: a failure code must be read twice
/// in a row to fail.
#[derive(Debug, Default, Clone)]
pub struct PassiveMonitor {
    pub acked: bool,
    pub saw_ongoing: bool,
    pub saw_idle: bool,
    pending_error: Option<u32>,
    pub unconfirmed_errors: Vec<u32>,
}

impl PassiveMonitor {
    /// `Err` when the FUS refused UPGRADE or confirmed an error.
    pub fn on_result(&mut self, result: &OperatorResult) -> Result<(), String> {
        if result.command.as_deref() == Some(UPGRADE_ACK_COMMAND) {
            self.acked = true;
            if result.status != 0 {
                return Err(format!(
                    "The FUS refused the UPGRADE command: status {:#04x} ({}).",
                    result.status,
                    shci_cmd_status_string(result.status)
                ));
            }
            return Ok(());
        }

        let state = fus_state(result.status);
        let error = result.error.unwrap_or(0);

        if let Some(pending) = self.pending_error.take() {
            if state == FusState::Error && error == pending {
                return Err(format!(
                    "The FUS reported an error during the upgrade (read twice): {}",
                    operator_error_string(error)
                ));
            }
            if !self.unconfirmed_errors.contains(&pending) {
                self.unconfirmed_errors.push(pending);
            }
        }

        match state {
            FusState::FwUpgradeOngoing | FusState::FusUpgradeOngoing | FusState::ServiceOngoing => {
                self.saw_ongoing = true
            }
            FusState::Error if is_fus_failure_code(error) => self.pending_error = Some(error),
            FusState::Idle => self.saw_idle = true,
            FusState::Error | FusState::Unknown => {}
        }
        Ok(())
    }
}

/// The serial side of the follow-up (UPGRADE here, DELETE in `fus_delete`), so that it can run against a fake
/// board in the tests.
pub(crate) trait OperatorIo {
    fn send(&mut self, cmd: &[u8]) -> Result<(), String>;
    /// A complete line if one is there, without waiting.
    fn poll_line(&mut self) -> Result<Option<String>, String>;
    /// Time since the follow-up started.
    fn elapsed(&self) -> Duration;
    async fn sleep(&mut self, duration: Duration);
    async fn log(&mut self, entry: LogType);
}

fn check_total<I: OperatorIo>(io: &I) -> Result<(), String> {
    if io.elapsed() >= TOTAL_TIMEOUT {
        return Err(format!(
            "The FUS did not finish within {} s. Do not unplug the board: wait one minute, \
             then start again.",
            TOTAL_TIMEOUT.as_secs()
        ));
    }
    Ok(())
}

async fn log_state<I: OperatorIo>(io: &mut I, result: &OperatorResult) {
    io.log(LogType::Info(format!(
        "[upgrade] {} {}s  |  status: {} ({})  |  error: {} ({})",
        result.command.as_deref().unwrap_or("?"),
        io.elapsed().as_secs(),
        result.status,
        upgrade_status_string(result.status),
        result.error.unwrap_or(0),
        operator_error_string(result.error.unwrap_or(0))
    )))
    .await;
}

/// Feeds a line that is not a VERSION answer to the passive monitor.
async fn on_operator_line<I: OperatorIo>(
    io: &mut I,
    passive: &mut PassiveMonitor,
    line: &str,
    last_logged: &mut Option<(Option<String>, u32, Option<u32>)>,
) -> Result<(), String> {
    if line.trim().is_empty() {
        return Ok(());
    }
    let Ok(result) = serde_json::from_str::<OperatorResult>(line) else {
        // A line cut by a reset of the board.
        io.log(LogType::Warning(format!(
            "[upgrade] unreadable line ignored: {line}"
        )))
        .await;
        return Ok(());
    };
    let key = (result.command.clone(), result.status, result.error);
    if last_logged.as_ref() != Some(&key) {
        log_state(io, &result).await;
        *last_logged = Some(key);
    }
    passive.on_result(&result)
}

/// Sends VERSION once and waits for its answer. Other lines go to the
/// passive monitor. `None` when no answer came.
async fn ask_version<I: OperatorIo>(
    io: &mut I,
    passive: &mut PassiveMonitor,
    last_logged: &mut Option<(Option<String>, u32, Option<u32>)>,
) -> Result<Option<OperatorVersionResult>, String> {
    io.send(VERSION_CMD)?;
    let sent = io.elapsed();
    while io.elapsed() - sent < VERSION_ANSWER_WAIT {
        let Some(line) = io.poll_line()? else {
            io.sleep(POLL_PAUSE).await;
            continue;
        };
        if let Ok(version) = serde_json::from_str::<OperatorVersionResult>(&line) {
            return Ok(Some(version));
        }
        on_operator_line(io, passive, &line, last_logged).await?;
    }
    Ok(None)
}

/// Reads VERSION until the goal is reached or `until` (time since the
/// start) has passed. Returns the goal text, and the last answer.
async fn observe<I: OperatorIo>(
    io: &mut I,
    goal: UpgradeGoal,
    until: Duration,
    passive: &mut PassiveMonitor,
    last_logged: &mut Option<(Option<String>, u32, Option<u32>)>,
    last_seen: &mut Option<VersionSeen>,
) -> Result<Option<String>, String> {
    let until = until.min(TOTAL_TIMEOUT);
    loop {
        check_total(io)?;
        if let Some(version) = ask_version(io, passive, last_logged).await? {
            let seen = classify_version(&version);
            if last_seen.as_ref() != Some(&seen) {
                io.log(LogType::Info(format!(
                    "[version] {}s  |  {}",
                    io.elapsed().as_secs(),
                    match &seen {
                        VersionSeen::StackRunning { text, .. } =>
                            format!("wireless stack v{text} running"),
                        VersionSeen::Fus {
                            fus_version,
                            ws_version,
                        } => format!(
                            "FUS v{} running, wireless stack v{} installed",
                            fus_version_string(*fus_version),
                            fus_version_string(*ws_version)
                        ),
                    }
                )))
                .await;
            }
            let reached = goal_reached(goal, &seen, last_seen.as_ref());
            *last_seen = Some(seen);
            if let Some(text) = reached {
                return Ok(Some(text));
            }
        }
        if io.elapsed() >= until {
            return Ok(None);
        }
        io.sleep(VERSION_INTERVAL).await;
    }
}

/// Sends UPGRADE and follows it (see the module documentation). Returns the
/// version reached, as text.
pub(crate) async fn run_upgrade<I: OperatorIo>(
    io: &mut I,
    goal: UpgradeGoal,
) -> Result<String, String> {
    io.send(UPGRADE_CMD)?;

    let mut passive = PassiveMonitor::default();
    let mut last_logged = None;
    let mut last_line = io.elapsed();

    // 1. Only read what the operator prints by itself.
    loop {
        check_total(io)?;
        match io.poll_line()? {
            Some(line) => {
                last_line = io.elapsed();
                on_operator_line(io, &mut passive, &line, &mut last_logged).await?;
                if passive.saw_idle {
                    break;
                }
            }
            None => {
                if io.elapsed() - last_line >= SILENCE {
                    break;
                }
                io.sleep(POLL_PAUSE).await;
            }
        }
    }

    io.log(LogType::Info(format!(
        "[upgrade] {}s  |  acknowledged: {}, ONGOING state seen: {}. Checking with VERSION \
         (it does not stop the wireless stack). Do not unplug the board.",
        io.elapsed().as_secs(),
        if passive.acked { "yes" } else { "no" },
        if passive.saw_ongoing { "yes" } else { "no" }
    )))
    .await;

    // 2. VERSION only.
    let mut last_seen = None;
    let until = io.elapsed() + OBSERVE_WINDOW;
    let mut reached = observe(
        io,
        goal,
        until,
        &mut passive,
        &mut last_logged,
        &mut last_seen,
    )
    .await?;

    // 3. Stack installed but CPU2 left on the FUS: START once.
    if reached.is_none() {
        match end_of_observation(goal, last_seen.as_ref()) {
            EndDecision::Fail(e) => return Err(e),
            EndDecision::SendStart => {
                io.log(LogType::Info(
                    "[upgrade] the FUS reports the new stack but has not started it: sending START."
                        .into(),
                ))
                .await;
                io.send(START_CMD)?;
                let until = io.elapsed() + START_WINDOW;
                reached = observe(
                    io,
                    goal,
                    until,
                    &mut passive,
                    &mut last_logged,
                    &mut last_seen,
                )
                .await?;
                if reached.is_none() {
                    return Err(
                        "START was sent but the wireless stack does not run: the install could \
                         not be confirmed. Power-cycle the board, then check the wireless stack \
                         (for example BLE)."
                            .to_string(),
                    );
                }
            }
        }
    }

    for error in &passive.unconfirmed_errors {
        io.log(LogType::Warning(format!(
            "[upgrade] error read once and not confirmed: {}",
            operator_error_string(*error)
        )))
        .await;
    }

    Ok(reached.unwrap_or_default())
}

/// Reads what the serial port has without blocking for more than the port
/// timeout, and at most 512 bytes. Returns a line once it is complete; a
/// partial line stays in `lines` for the next call.
pub fn poll_serial_line(
    port: &mut Box<dyn serialport::SerialPort>,
    lines: &mut LineBuffer,
) -> Result<Option<String>, String> {
    let mut buf = [0u8];
    for _ in 0..512 {
        match port.read(&mut buf) {
            Ok(0) => return Ok(None),
            Ok(_) => {
                if let Some(line) = lines.push(buf[0]) {
                    return Ok(Some(line));
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(None)
            }
            Err(e) => return Err(format!("Failed to read data. Error: {e}")),
        }
    }
    Ok(None)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::VecDeque;

    use super::*;

    /// (command, now) -> lines to print, each with its delay.
    type Answer = Box<dyn FnMut(&str, Duration) -> Vec<(Duration, String)>>;

    /// A board that answers the operator commands from a script, and
    /// records every command sent. Time only moves in `sleep`.
    pub(crate) struct FakeBoard {
        pub(crate) now: Duration,
        pub(crate) sent: Vec<String>,
        pending: VecDeque<(Duration, String)>,
        answer: Answer,
        pub(crate) logs: Vec<String>,
    }

    impl FakeBoard {
        pub(crate) fn new(
            answer: impl FnMut(&str, Duration) -> Vec<(Duration, String)> + 'static,
        ) -> Self {
            Self {
                now: Duration::ZERO,
                sent: Vec::new(),
                pending: VecDeque::new(),
                answer: Box::new(answer),
                logs: Vec::new(),
            }
        }

        pub(crate) fn sent(&self, cmd: &str) -> usize {
            self.sent.iter().filter(|c| *c == cmd).count()
        }
    }

    impl OperatorIo for FakeBoard {
        fn send(&mut self, cmd: &[u8]) -> Result<(), String> {
            let cmd = String::from_utf8_lossy(cmd).trim().to_string();
            let now = self.now;
            for (delay, line) in (self.answer)(&cmd, now) {
                self.pending.push_back((now + delay, line));
            }
            self.pending.make_contiguous().sort_by_key(|(t, _)| *t);
            self.sent.push(cmd);
            Ok(())
        }

        fn poll_line(&mut self) -> Result<Option<String>, String> {
            match self.pending.front() {
                Some((t, _)) if *t <= self.now => Ok(self.pending.pop_front().map(|(_, l)| l)),
                _ => Ok(None),
            }
        }

        fn elapsed(&self) -> Duration {
            self.now
        }

        async fn sleep(&mut self, duration: Duration) {
            self.now += duration;
        }

        async fn log(&mut self, entry: LogType) {
            self.logs.push(format!("{entry:?}"));
        }
    }

    const ACK: &str = r#"{"command": "Upgrade", "status": 0}"#;
    const V_RUNNING_1_20: &str = r#"{"command": "Version", "status": 0, "fus_version": 0, "copro_fw_version": "1.20.0", "ws_version": 118292500}"#;
    const V_RUNNING_1_19: &str = r#"{"command": "Version", "status": 0, "fus_version": 0, "copro_fw_version": "1.19.0", "ws_version": 118292500}"#;
    const V_FUS_STACK_1_20: &str = r#"{"command": "Version", "status": 0, "fus_version": 16908288, "copro_fw_version": "1.20.0", "ws_version": 18087938}"#;
    const V_FUS_NO_STACK: &str = r#"{"command": "Version", "status": 0, "fus_version": 16908288, "copro_fw_version": "0.0.0", "ws_version": 0}"#;
    const V_FUS_1_1: &str = r#"{"command": "Version", "status": 0, "fus_version": 16842752, "copro_fw_version": "0.0.0", "ws_version": 0}"#;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn run(board: &mut FakeBoard, goal: UpgradeGoal) -> Result<String, String> {
        async_io::block_on(run_upgrade(board, goal))
    }

    const STACK: UpgradeGoal = UpgradeGoal::Stack { expected: (1, 20) };

    #[test]
    fn v1c_sequence_ack_silence_stack_running_succeeds_without_status() {
        // What the V1c did: ack, silence (the FUS installs, resets the
        // board and starts the stack in < 5 s), VERSION shows it running.
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "UPGRADE" => vec![(ms(180), ACK.into())],
            "VERSION" => vec![(ms(10), V_RUNNING_1_20.into())],
            _ => vec![],
        });
        assert_eq!(run(&mut board, STACK), Ok("1.20.0".to_string()));
        assert_eq!(board.sent, vec!["UPGRADE", "VERSION"]);
        assert_eq!(board.sent("STATUS"), 0);
        assert_eq!(board.sent("START"), 0);
        // Silence first: VERSION only after 5 s.
        assert!(board.now >= SILENCE, "{:?}", board.now);
    }

    #[test]
    fn operator_states_then_idle_then_running_stack() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "UPGRADE" => vec![
                (ms(100), ACK.into()),
                (
                    ms(200),
                    r#"{"command": "Upgrade(status)", "status": 16, "error": 0}"#.into(),
                ),
                (
                    ms(300),
                    r#"{"command": "Upgrade(status)", "status": 16, "error": 6}"#.into(),
                ),
                (
                    ms(400),
                    r#"{"command": "Upgrade(status)", "status": 0, "error": 0}"#.into(),
                ),
            ],
            "VERSION" => vec![(ms(10), V_RUNNING_1_20.into())],
            _ => vec![],
        });
        assert_eq!(run(&mut board, STACK), Ok("1.20.0".to_string()));
        assert_eq!(board.sent("STATUS"), 0);
        // IDLE from the operator's own loop: no need to wait for the silence.
        assert!(board.now < SILENCE, "{:?}", board.now);
    }

    #[test]
    fn stack_installed_but_not_started_gets_one_start() {
        let started = std::rc::Rc::new(std::cell::Cell::new(false));
        let s = started.clone();
        let mut board = FakeBoard::new(move |cmd, _| match cmd {
            "UPGRADE" => vec![(ms(100), ACK.into())],
            "VERSION" if s.get() => vec![(ms(10), V_RUNNING_1_20.into())],
            "VERSION" => vec![(ms(10), V_FUS_STACK_1_20.into())],
            "START" => {
                s.set(true);
                vec![]
            }
            _ => vec![],
        });
        assert_eq!(run(&mut board, STACK), Ok("1.20.0".to_string()));
        assert!(started.get());
        assert_eq!(board.sent("START"), 1);
        assert_eq!(board.sent("STATUS"), 0);
        assert!(board.now >= SILENCE + OBSERVE_WINDOW);
    }

    #[test]
    fn stack_late_to_start_is_waited_for() {
        // FUS still on CPU2 for 20 s, then the stack runs: no START.
        let mut board = FakeBoard::new(|cmd, now| match cmd {
            "UPGRADE" => vec![(ms(100), ACK.into())],
            "VERSION" if now < Duration::from_secs(20) => vec![(ms(10), V_FUS_NO_STACK.into())],
            "VERSION" => vec![(ms(10), V_RUNNING_1_20.into())],
            _ => vec![],
        });
        assert_eq!(run(&mut board, STACK), Ok("1.20.0".to_string()));
        assert_eq!(board.sent("START"), 0);
        assert_eq!(board.sent("STATUS"), 0);
    }

    #[test]
    fn no_stack_after_the_install_fails_without_start() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "UPGRADE" => vec![(ms(100), ACK.into())],
            "VERSION" => vec![(ms(10), V_FUS_NO_STACK.into())],
            _ => vec![],
        });
        let err = run(&mut board, STACK).unwrap_err();
        assert!(err.contains("no wireless stack"), "{err}");
        assert_eq!(board.sent("START"), 0);
        assert_eq!(board.sent("STATUS"), 0);
    }

    #[test]
    fn other_stack_running_fails_without_start() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "UPGRADE" => vec![(ms(100), ACK.into())],
            "VERSION" => vec![(ms(10), V_RUNNING_1_19.into())],
            _ => vec![],
        });
        let err = run(&mut board, STACK).unwrap_err();
        assert!(err.contains("v1.19.0"), "{err}");
        assert_eq!(board.sent("START"), 0);
        assert_eq!(board.sent("STATUS"), 0);
    }

    #[test]
    fn refused_upgrade_fails_at_once() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "UPGRADE" => vec![(ms(100), r#"{"command": "Upgrade", "status": 255}"#.into())],
            _ => vec![],
        });
        let err = run(&mut board, STACK).unwrap_err();
        assert!(err.contains("NOT_SUPPORTED"), "{err}");
        assert_eq!(board.sent, vec!["UPGRADE"]);
    }

    #[test]
    fn error_state_read_twice_fails() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "UPGRADE" => vec![
                (ms(100), ACK.into()),
                (
                    ms(200),
                    r#"{"command": "Upgrade(status)", "status": 255, "error": 3}"#.into(),
                ),
                (
                    ms(300),
                    r#"{"command": "Upgrade(status)", "status": 255, "error": 3}"#.into(),
                ),
            ],
            _ => vec![],
        });
        let err = run(&mut board, STACK).unwrap_err();
        assert!(err.contains("IMG_NOT_AUTHENTIC"), "{err}");
        assert_eq!(board.sent("STATUS"), 0);
    }

    #[test]
    fn error_state_read_once_is_only_a_warning() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "UPGRADE" => vec![
                (ms(100), ACK.into()),
                (
                    ms(200),
                    r#"{"command": "Upgrade(status)", "status": 255, "error": 3}"#.into(),
                ),
                (
                    ms(300),
                    r#"{"command": "Upgrade(status)", "status": 0, "error": 0}"#.into(),
                ),
            ],
            "VERSION" => vec![(ms(10), V_RUNNING_1_20.into())],
            _ => vec![],
        });
        assert_eq!(run(&mut board, STACK), Ok("1.20.0".to_string()));
        assert!(board.logs.iter().any(|l| l.contains("not confirmed")));
    }

    #[test]
    fn silent_board_fails_within_the_bound() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "UPGRADE" => vec![(ms(100), ACK.into())],
            _ => vec![],
        });
        let err = run(&mut board, STACK).unwrap_err();
        assert!(err.contains("No answer to VERSION"), "{err}");
        assert!(board.now <= TOTAL_TIMEOUT, "{:?}", board.now);
        assert_eq!(board.sent("STATUS"), 0);
        assert_eq!(board.sent("START"), 0);
    }

    #[test]
    fn fus_upgrade_succeeds_on_the_new_fus_version() {
        let mut board = FakeBoard::new(|cmd, now| match cmd {
            "UPGRADE" => vec![(ms(100), ACK.into())],
            "VERSION" if now < Duration::from_secs(15) => vec![(ms(10), V_FUS_1_1.into())],
            "VERSION" => vec![(ms(10), V_FUS_STACK_1_20.into())],
            _ => vec![],
        });
        assert_eq!(
            run(&mut board, UpgradeGoal::Fus),
            Ok("FUS v1.2.0".to_string())
        );
        assert_eq!(board.sent("STATUS"), 0);
        assert_eq!(board.sent("START"), 0);
    }

    #[test]
    fn fus_upgrade_never_confirmed_fails_without_start() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "UPGRADE" => vec![(ms(100), ACK.into())],
            "VERSION" => vec![(ms(10), V_FUS_1_1.into())],
            _ => vec![],
        });
        let err = run(&mut board, UpgradeGoal::Fus).unwrap_err();
        assert!(err.contains("v1.1.0"), "{err}");
        assert_eq!(board.sent("START"), 0);
        assert_eq!(board.sent("STATUS"), 0);
    }

    const V_ZEROS: &str = r#"{"command": "Version", "status": 0, "fus_version": 0, "copro_fw_version": "0.0.0", "ws_version": 0}"#;

    #[test]
    fn fus_upgrade_ignores_zeros_and_needs_two_stack_readings() {
        let zeros: OperatorVersionResult = serde_json::from_str(V_ZEROS).unwrap();
        let zeros = classify_version(&zeros);
        let running: OperatorVersionResult = serde_json::from_str(V_RUNNING_1_20).unwrap();
        let running = classify_version(&running);
        let fus = UpgradeGoal::Fus;

        // Table not filled yet: never done, even read twice.
        assert_eq!(goal_reached(fus, &zeros, None), None);
        assert_eq!(goal_reached(fus, &zeros, Some(&zeros)), None);
        // A real stack version: done only on the second identical reading.
        assert_eq!(goal_reached(fus, &running, Some(&zeros)), None);
        assert!(goal_reached(fus, &running, Some(&running)).is_some());

        // Through the follow-up: zeros for 10 s, then the stack runs.
        let mut board = FakeBoard::new(|cmd, now| match cmd {
            "UPGRADE" => vec![(ms(100), ACK.into())],
            "VERSION" if now < Duration::from_secs(10) => vec![(ms(10), V_ZEROS.into())],
            "VERSION" => vec![(ms(10), V_RUNNING_1_20.into())],
            _ => vec![],
        });
        let done = run(&mut board, fus).unwrap();
        assert!(done.contains("1.20.0"), "{done}");
        assert!(board.now >= Duration::from_secs(12), "{:?}", board.now);
        assert!(board.sent("VERSION") >= 4);
        assert_eq!(board.sent("STATUS"), 0);
        assert_eq!(board.sent("START"), 0);

        // Zeros only: not confirmed.
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "UPGRADE" => vec![(ms(100), ACK.into())],
            "VERSION" => vec![(ms(10), V_ZEROS.into())],
            _ => vec![],
        });
        assert!(run(&mut board, fus).is_err());
        assert_eq!(board.sent("START"), 0);
    }

    #[test]
    fn stack_goal_ignores_zeros() {
        let zeros: OperatorVersionResult = serde_json::from_str(V_ZEROS).unwrap();
        let zeros = classify_version(&zeros);
        assert_eq!(goal_reached(STACK, &zeros, Some(&zeros)), None);
    }

    #[test]
    fn classifies_version_answers() {
        let v: OperatorVersionResult = serde_json::from_str(V_RUNNING_1_20).unwrap();
        assert_eq!(
            classify_version(&v),
            VersionSeen::StackRunning {
                version: Some((1, 20)),
                text: "1.20.0".into()
            }
        );
        let v: OperatorVersionResult = serde_json::from_str(V_FUS_STACK_1_20).unwrap();
        assert_eq!(
            classify_version(&v),
            VersionSeen::Fus {
                fus_version: 0x0102_0000,
                ws_version: 0x0114_0002
            }
        );
        assert_eq!(
            end_of_observation(STACK, Some(&classify_version(&v))),
            EndDecision::SendStart
        );
    }
}
