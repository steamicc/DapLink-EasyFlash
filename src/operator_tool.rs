use std::time::Duration;

use serde::Deserialize;

#[allow(unused)]
#[derive(Debug, Default, Clone, Deserialize)]
pub struct OperatorVersionResult {
    pub status: u32,
    pub fus_version: u32,
    pub copro_fw_version: String,
    pub ws_version: u32,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct OperatorResult {
    /// `"Upgrade"` for the acknowledgement of the UPGRADE command,
    /// `"Upgrade(status)"` for the FUS states the operator prints after it,
    /// `"Status"` for the answer to STATUS. Absent from the DELETE answer,
    /// whose key is spelled `"command "` by the operator.
    #[serde(default)]
    pub command: Option<String>,
    pub status: u32,
    pub error: Option<u32>,
}

/// `command` of the line the operator prints right after calling
/// `SHCI_C2_FUS_FwUpgrade`: its `status` is the `SHCI_CmdStatus_t` returned
/// by that call, not a FUS state.
pub const UPGRADE_ACK_COMMAND: &str = "Upgrade";

pub fn operator_error_string(error_code: u32) -> &'static str {
    match error_code{
        0x00 => "FUS_STATE_NO_ERROR => No error occurred.",
        0x01 => "FUS_STATE_IMG_NOT_FOUND => Firmware/FUS upgrade requested but no image found. (such as image header corrupted or flash memory corrupted)",
        0x02 => "FUS_STATE_IMC_CORRUPT => Firmware/FUS upgrade requested, image found, authentic but not integer (corruption on the data)",
        0x03 => "FUS_STATE_IMG_NOT_AUTHENTIC => Firmware/FUS upgrade requested, image found, but its signature is not valid (wrong signature, wrong signature header)",
        0x04 => "FUS_STATE_NO_ENOUGH_SPACE => Firmware/FUS upgrade requested, image found and authentic, but there is no enough space to install it due to the already installed image. Install the stack in a lower location then try again.",
        0x05 => "FUS_IMAGE_USRABORT => Operation aborted by user or power off occurred",
        0x06 => "FUS_IMAGE_ERSERROR => Flash Erase Error",
        0x07 => "FUS_IMAGE_WRTERROR => Flash Write Error",
        0x08 => "FUS_AUTH_TAG_ST_NOTFOUND => STMicroelectronics Authentication tag not found error in the image",
        0x09 => "FUS_AUTH_TAG_CUST_NOTFOUND => Customer Authentication tag not found in the image",
        0x0A => "FUS_AUTH_KEY_LOCKED => The key that the user tries to load is currently locked",
        0x11 => "FUS_FW_ROLLBACK_ERROR",
        0xFE => "FUS_STATE_NOT_RUNNING => The FUS is not running (the wireless stack runs on CPU2)",
        0xFF => "FUS_STATE_ERR_UNKNOWN",
        _ => "Unknown code"
    }
}

/// Name of the `SHCI_CmdStatus_t` returned by `SHCI_C2_FUS_FwUpgrade`
/// (`shci.h` of STM32CubeWB).
pub fn shci_cmd_status_string(status: u32) -> &'static str {
    match status {
        0x00 => "SHCI_Success",
        0x01 => "SHCI_UNKNOWN_CMD",
        0x07 => "SHCI_MEMORY_CAPACITY_EXCEEDED_ERR_CODE",
        0x11 => "SHCI_ERR_UNSUPPORTED_FEATURE",
        0x12 => "SHCI_ERR_INVALID_HCI_CMD_PARAMS",
        0x42 => "SHCI_ERR_INVALID_PARAMS",
        0x92 => "SHCI_ERR_INVALID_PARAMS_V2",
        0xFF => "SHCI_FUS_CMD_NOT_SUPPORTED (the wireless stack, not the FUS, answered)",
        _ => "Unknown status code",
    }
}

/// Families of the value returned by `SHCI_C2_FUS_GetState`
/// (`FUS_STATE_VALUE_*` in `shci.h`, FUS_GET_STATE in AN5185).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FusState {
    /// 0x00
    Idle,
    /// 0x10..=0x1F: wireless stack install ongoing.
    FwUpgradeOngoing,
    /// 0x20..=0x2F: FUS upgrade ongoing.
    FusUpgradeOngoing,
    /// 0x30..=0x3F: other service ongoing.
    ServiceOngoing,
    /// 0xFF: the error code tells why (or that the FUS is not running).
    Error,
    /// Any other value: not defined by ST.
    Unknown,
}

pub fn fus_state(status: u32) -> FusState {
    match status {
        0x00 => FusState::Idle,
        0x10..=0x1F => FusState::FwUpgradeOngoing,
        0x20..=0x2F => FusState::FusUpgradeOngoing,
        0x30..=0x3F => FusState::ServiceOngoing,
        0xFF => FusState::Error,
        _ => FusState::Unknown,
    }
}

pub fn upgrade_status_string(status_code: u32) -> &'static str {
    match fus_state(status_code) {
        FusState::Idle => "FUS_STATE_IDLE",
        FusState::FwUpgradeOngoing => "FUS_STATE_FW_UPGRD_ONGOING",
        FusState::FusUpgradeOngoing => "FUS_STATE_FUS_UPGRD_ONGOING",
        FusState::ServiceOngoing => "FUS_STATE_SERVICE_ONGOING",
        FusState::Error => "FUS_STATE_ERROR",
        FusState::Unknown => "Unknown status code",
    }
}

/// Error codes that mean the requested install or upgrade has failed
/// (`SHCI_FUS_GetState_ErrorCode_t`, 0x01 to 0x0A and 0x11). 0xFE
/// (FUS not running) and 0xFF (unknown) are not in this list: they are
/// what CPU2 answers while it runs the wireless stack or reboots, which
/// can happen between two states of a successful upgrade.
///
/// The error byte only means something when the state is 0xFF
/// (`shci.h`): `SHCI_C2_FUS_GetState` copies it from an uninitialised
/// buffer whatever the state.
pub fn is_fus_failure_code(error: u32) -> bool {
    matches!(error, 0x01..=0x0A | 0x11)
}

/// What to do after a line from the operator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradeProgress {
    /// The upgrade is not finished: keep reading (and polling).
    Waiting,
    /// The FUS is back to idle after the upgrade, with no error.
    Done,
    /// The FUS refused the command or reported an error.
    Failed(String),
}

/// Follows a FUS upgrade (wireless stack install or FUS upgrade) from the
/// lines of the operator, until the FUS reports that it is finished.
///
/// The first `status: 0` the operator prints is the acknowledgement of
/// `SHCI_C2_FUS_FwUpgrade` (`SHCI_Success`), not the end of the upgrade.
/// The upgrade is finished when `SHCI_C2_FUS_GetState` returns
/// `FUS_STATE_IDLE` after it: once the FUS has been seen working
/// (`*_ONGOING`), or once the operator has been restarted (the FUS reboots
/// the device while it installs, which also restarts the operator), so that
/// an idle state read before the FUS starts is not taken for the end.
/// `Done` is not a proof that the image was installed: the caller checks
/// the installed version afterwards.
///
/// The error byte is only read when the state is 0xFF, and a 0xFF state
/// with a failure code must be read twice in a row to fail: 0xFF is also
/// `SHCI_FUS_CMD_NOT_SUPPORTED`, answered by the wireless stack.
#[derive(Debug, Default, Clone)]
pub struct UpgradeMonitor {
    acked: bool,
    saw_ongoing: bool,
    operator_restarted: bool,
    /// 0xFF + failure code read once, waiting for a second read.
    pending_error: Option<u32>,
    /// Failure codes read once and not confirmed.
    unconfirmed_errors: Vec<u32>,
    last_state: Option<(u32, u32)>,
}

impl UpgradeMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one parsed line of the operator.
    pub fn on_result(&mut self, result: &OperatorResult) -> UpgradeProgress {
        if result.command.as_deref() == Some(UPGRADE_ACK_COMMAND) {
            self.on_ack(result.status)
        } else {
            self.on_state(result.status, result.error.unwrap_or(0))
        }
    }

    /// Acknowledgement of the UPGRADE command (`SHCI_CmdStatus_t`).
    pub fn on_ack(&mut self, status: u32) -> UpgradeProgress {
        self.acked = true;
        if status == 0 {
            UpgradeProgress::Waiting
        } else {
            UpgradeProgress::Failed(format!(
                "The FUS refused the UPGRADE command: status {status:#04x} ({}).",
                shci_cmd_status_string(status)
            ))
        }
    }

    /// One `SHCI_C2_FUS_GetState` result (state, error code).
    pub fn on_state(&mut self, status: u32, error: u32) -> UpgradeProgress {
        self.last_state = Some((status, error));
        let state = fus_state(status);

        // A failure code read once: fail only if the next read confirms it.
        if let Some(pending) = self.pending_error.take() {
            if state == FusState::Error && error == pending {
                return UpgradeProgress::Failed(format!(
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
                self.saw_ongoing = true;
                UpgradeProgress::Waiting
            }
            FusState::Error => {
                if is_fus_failure_code(error) {
                    self.pending_error = Some(error);
                }
                // 0xFF with 0xFE (not running), 0x00 or 0xFF: CPU2 runs the
                // wireless stack or is rebooting. The next GetState switches
                // it to the FUS, so keep polling.
                UpgradeProgress::Waiting
            }
            FusState::Idle if self.saw_ongoing || self.operator_restarted => UpgradeProgress::Done,
            // Idle before the FUS was seen working: not the end yet.
            FusState::Idle => UpgradeProgress::Waiting,
            FusState::Unknown => UpgradeProgress::Waiting,
        }
    }

    /// True once a `*_ONGOING` state has been read.
    pub fn saw_ongoing(&self) -> bool {
        self.saw_ongoing
    }

    /// Failure codes read once with state 0xFF and not confirmed by the
    /// next read.
    pub fn unconfirmed_errors(&self) -> &[u32] {
        &self.unconfirmed_errors
    }

    /// The operator has stopped printing states: the FUS has reset the
    /// device (or the operator loop has ended), so the states now come from
    /// STATUS commands sent to the restarted operator.
    pub fn on_operator_silent(&mut self) {
        self.operator_restarted = true;
    }

    pub fn operator_restarted(&self) -> bool {
        self.operator_restarted
    }

    /// Fails once `elapsed` (time since UPGRADE was sent) reaches `limit`.
    pub fn check_deadline(&self, elapsed: Duration, limit: Duration) -> Option<UpgradeProgress> {
        if elapsed < limit {
            return None;
        }

        let last = match self.last_state {
            Some((status, error)) => format!(
                "last FUS state {status:#04x} ({}), error {error:#04x} ({})",
                upgrade_status_string(status),
                operator_error_string(error)
            ),
            None if self.acked => "no FUS state received after the acknowledgement".to_string(),
            None => "no answer to the UPGRADE command".to_string(),
        };

        Some(UpgradeProgress::Failed(format!(
            "The FUS did not report the end of the upgrade within {} s ({last}). \
             Do not unplug the board: wait one minute, then start again.",
            limit.as_secs()
        )))
    }
}

/// Checks the wireless stack version read with VERSION after an install
/// (`WirelessStackVersion` of the FUS device information table: major,
/// minor and sub version in the three upper bytes). Returns the version as
/// text when its major and minor are the expected ones.
pub fn check_installed_stack(ws_version: u32, expected: (u32, u32)) -> Result<String, String> {
    let major = (ws_version >> 24) & 0xFF;
    let minor = (ws_version >> 16) & 0xFF;
    let sub = (ws_version >> 8) & 0xFF;
    let found = format!("{major}.{minor}.{sub}");

    if ws_version == 0 {
        return Err("The FUS reports no wireless stack (version 0).".to_string());
    }

    if (major, minor) != expected {
        return Err(format!(
            "The FUS reports wireless stack v{found} (0x{ws_version:08X}), expected v{}.{}.x.",
            expected.0, expected.1
        ));
    }

    Ok(found)
}

/// Major and minor of the `copro_fw_version` text of VERSION ("1.20.0"),
/// which the operator gets from `SHCI_GetWirelessFwInfo`.
pub fn parse_copro_version(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// Decision after reading VERSION following a wireless stack install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StackCheck {
    /// The FUS reports the expected stack (version as text).
    Confirmed(String),
    /// Not yet: the FUS refreshes its information table when CPU2 boots,
    /// so right after the install it can still show 0 or the old stack.
    KeepWaiting,
    /// Still not the expected stack at the end of the window.
    Failed(String),
}

/// `reply` is the last VERSION answer (`ws_version`, `copro_fw_version`),
/// `None` if none came yet. The stack is confirmed when either field has
/// the expected major.minor: `ws_version` is read at a fixed offset of the
/// table, which only holds the stack version while the FUS runs, and
/// `copro_fw_version` comes from `SHCI_GetWirelessFwInfo`, which reads the
/// table the right way whatever runs on CPU2.
pub fn stack_check(
    reply: Option<(u32, &str)>,
    expected: (u32, u32),
    elapsed: Duration,
    window: Duration,
) -> StackCheck {
    let last = match reply {
        Some((ws_version, copro)) => {
            if let Ok(version) = check_installed_stack(ws_version, expected) {
                return StackCheck::Confirmed(version);
            }
            if parse_copro_version(copro) == Some(expected) {
                return StackCheck::Confirmed(copro.trim().to_string());
            }
            check_installed_stack(ws_version, expected)
                .err()
                .unwrap_or_default()
        }
        None => "No answer to VERSION.".to_string(),
    };

    if elapsed < window {
        return StackCheck::KeepWaiting;
    }

    StackCheck::Failed(format!(
        "The wireless stack version could not be confirmed {} s after the install. {last} \
         Power-cycle the board, then check the wireless stack (for example BLE), or start again.",
        window.as_secs()
    ))
}

/// Splits the bytes of the serial port into lines. Keeps a partial line
/// between reads, drops `\r`, and drops a line that grows unreasonably long
/// (noise on the serial port while the target resets).
#[derive(Debug, Default)]
pub struct LineBuffer {
    buf: Vec<u8>,
}

impl LineBuffer {
    const MAX_LINE: usize = 1024;

    pub fn push(&mut self, byte: u8) -> Option<String> {
        match byte {
            b'\n' => {
                let line = String::from_utf8_lossy(&self.buf).into_owned();
                self.buf.clear();
                Some(line)
            }
            b'\r' => None,
            _ => {
                if self.buf.len() >= Self::MAX_LINE {
                    self.buf.clear();
                }
                self.buf.push(byte);
                None
            }
        }
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(json: &str) -> OperatorResult {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn parses_the_operator_lines() {
        let ack = line(r#"{"command": "Upgrade", "status": 0}"#);
        assert_eq!(ack.command.as_deref(), Some("Upgrade"));
        assert_eq!(ack.error, None);

        let state = line(r#"{"command": "Upgrade(status)", "status": 16, "error": 0}"#);
        assert_eq!(state.command.as_deref(), Some("Upgrade(status)"));
        assert_eq!((state.status, state.error), (0x10, Some(0)));

        let status = line(
            r#"{"command": "Status", "status": 0, "last_fus_status": 0, "last_ws_status": 0, "current_ws": 0}"#,
        );
        assert_eq!((status.status, status.error), (0, None));

        let delete = line(r#"{"command ": "Delete", "status": 0}"#);
        assert_eq!(delete.command, None);
    }

    #[test]
    fn classifies_fus_states() {
        assert_eq!(fus_state(0x00), FusState::Idle);
        assert_eq!(fus_state(0x10), FusState::FwUpgradeOngoing);
        assert_eq!(fus_state(0x1F), FusState::FwUpgradeOngoing);
        assert_eq!(fus_state(0x20), FusState::FusUpgradeOngoing);
        assert_eq!(fus_state(0x3F), FusState::ServiceOngoing);
        assert_eq!(fus_state(0xFF), FusState::Error);
        assert_eq!(fus_state(0x05), FusState::Unknown);
        assert_eq!(fus_state(0x40), FusState::Unknown);
        // 0xFF used to be shown as "SERVICE_ONGOING".
        assert_eq!(upgrade_status_string(0xFF), "FUS_STATE_ERROR");
    }

    #[test]
    fn ack_then_ongoing_then_idle_succeeds_only_at_the_end() {
        let mut m = UpgradeMonitor::new();
        // The acknowledgement has status 0: it is not the end.
        assert_eq!(
            m.on_result(&line(r#"{"command": "Upgrade", "status": 0}"#)),
            UpgradeProgress::Waiting
        );
        for _ in 0..3 {
            assert_eq!(
                m.on_result(&line(
                    r#"{"command": "Upgrade(status)", "status": 16, "error": 0}"#
                )),
                UpgradeProgress::Waiting
            );
        }
        assert_eq!(
            m.on_result(&line(
                r#"{"command": "Upgrade(status)", "status": 0, "error": 0}"#
            )),
            UpgradeProgress::Done
        );
    }

    #[test]
    fn fus_upgrade_across_a_reset_succeeds_on_idle_from_status() {
        let mut m = UpgradeMonitor::new();
        assert_eq!(m.on_ack(0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x20, 0), UpgradeProgress::Waiting);
        // The FUS reboots the device: the operator goes silent, then
        // answers STATUS. CPU2 may answer "not running" while it reboots.
        m.on_operator_silent();
        assert_eq!(m.on_state(0xFF, 0xFE), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x20, 0), UpgradeProgress::Waiting);
        assert_eq!(
            m.on_result(&line(
                r#"{"command": "Status", "status": 0, "last_fus_status": 0, "last_ws_status": 0, "current_ws": 0}"#
            )),
            UpgradeProgress::Done
        );
    }

    #[test]
    fn idle_before_the_fus_starts_is_not_the_end() {
        let mut m = UpgradeMonitor::new();
        assert_eq!(m.on_ack(0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x00, 0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x10, 0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x00, 0), UpgradeProgress::Done);

        // Never seen working, but idle again after the operator restarted.
        let mut m = UpgradeMonitor::new();
        assert_eq!(m.on_ack(0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x00, 0), UpgradeProgress::Waiting);
        m.on_operator_silent();
        assert!(m.operator_restarted());
        assert_eq!(m.on_state(0x00, 0), UpgradeProgress::Done);
    }

    #[test]
    fn error_state_read_twice_fails() {
        let mut m = UpgradeMonitor::new();
        assert_eq!(m.on_ack(0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x10, 0), UpgradeProgress::Waiting);
        // Once: could be the wireless stack answering 0xFF.
        assert_eq!(m.on_state(0xFF, 0x03), UpgradeProgress::Waiting);
        match m.on_state(0xFF, 0x03) {
            UpgradeProgress::Failed(msg) => assert!(msg.contains("IMG_NOT_AUTHENTIC"), "{msg}"),
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn single_error_state_then_idle_goes_on() {
        let mut m = UpgradeMonitor::new();
        assert_eq!(m.on_ack(0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x10, 0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0xFF, 0x03), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x00, 0), UpgradeProgress::Done);
        assert_eq!(m.unconfirmed_errors(), &[0x03]);

        // A different code on the second read does not confirm the first.
        let mut m = UpgradeMonitor::new();
        assert_eq!(m.on_state(0x10, 0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0xFF, 0x03), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0xFF, 0x06), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x10, 0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x00, 0), UpgradeProgress::Done);
        assert_eq!(m.unconfirmed_errors(), &[0x03, 0x06]);
    }

    #[test]
    fn error_byte_outside_the_error_state_is_ignored() {
        // GetState copies the error byte from an uninitialised buffer: it
        // only means something when the state is 0xFF.
        let mut m = UpgradeMonitor::new();
        assert_eq!(m.on_ack(0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x10, 0x06), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x10, 0x06), UpgradeProgress::Waiting);
        assert!(m.saw_ongoing());
        assert_eq!(m.on_state(0x00, 0x03), UpgradeProgress::Done);
        assert!(m.unconfirmed_errors().is_empty());
    }

    #[test]
    fn refused_command_fails() {
        let mut m = UpgradeMonitor::new();
        match m.on_result(&line(r#"{"command": "Upgrade", "status": 255}"#)) {
            UpgradeProgress::Failed(msg) => assert!(msg.contains("NOT_SUPPORTED"), "{msg}"),
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn timeout_fails() {
        let limit = Duration::from_secs(300);
        let mut m = UpgradeMonitor::new();
        assert_eq!(m.check_deadline(Duration::from_secs(0), limit), None);
        assert_eq!(m.on_ack(0), UpgradeProgress::Waiting);
        assert_eq!(m.on_state(0x10, 0), UpgradeProgress::Waiting);
        assert_eq!(m.check_deadline(Duration::from_secs(299), limit), None);
        match m.check_deadline(Duration::from_secs(300), limit) {
            Some(UpgradeProgress::Failed(msg)) => {
                assert!(msg.contains("300 s"), "{msg}");
                assert!(msg.contains("FW_UPGRD_ONGOING"), "{msg}");
            }
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn installed_stack_version_is_checked() {
        assert_eq!(
            check_installed_stack(0x0114_0002, (1, 20)),
            Ok("1.20.0".to_string())
        );
        assert_eq!(
            check_installed_stack(0x0114_0100, (1, 20)),
            Ok("1.20.1".to_string())
        );
        // Nothing installed (the stack was deleted before the install).
        assert!(check_installed_stack(0, (1, 20)).is_err());
        // The previous stack, or another one.
        let err = check_installed_stack(0x0113_0000, (1, 20)).unwrap_err();
        assert!(err.contains("v1.19.0"), "{err}");
        assert!(check_installed_stack(0x0214_0000, (1, 20)).is_err());
        assert!(check_installed_stack(0x0112_0000, (1, 18)).is_ok());
    }

    #[test]
    fn stale_then_good_stack_version_is_confirmed() {
        let window = Duration::from_secs(30);
        let t = Duration::from_secs;
        // Old stack still in the table right after IDLE.
        assert_eq!(
            stack_check(Some((0x0113_0000, "1.19.0")), (1, 20), t(0), window),
            StackCheck::KeepWaiting
        );
        assert_eq!(
            stack_check(None, (1, 20), t(3), window),
            StackCheck::KeepWaiting
        );
        assert_eq!(
            stack_check(Some((0x0114_0002, "1.20.0")), (1, 20), t(6), window),
            StackCheck::Confirmed("1.20.0".to_string())
        );
    }

    #[test]
    fn zero_stack_version_keeps_waiting() {
        let window = Duration::from_secs(30);
        assert_eq!(
            stack_check(Some((0, "0.0.0")), (1, 20), Duration::from_secs(10), window),
            StackCheck::KeepWaiting
        );
    }

    #[test]
    fn copro_version_confirms_when_the_stack_runs() {
        // With the stack running, the fixed offset no longer holds the
        // version, but SHCI_GetWirelessFwInfo does.
        assert_eq!(
            stack_check(
                Some((0x0001_2000, "1.20.0")),
                (1, 20),
                Duration::from_secs(1),
                Duration::from_secs(30)
            ),
            StackCheck::Confirmed("1.20.0".to_string())
        );
        assert_eq!(parse_copro_version("1.18.0"), Some((1, 18)));
        assert_eq!(parse_copro_version("garbage"), None);
    }

    #[test]
    fn always_stale_stack_version_fails_after_the_window() {
        let window = Duration::from_secs(30);
        let stale = Some((0x0113_0000, "1.19.0"));
        assert_eq!(
            stack_check(stale, (1, 20), Duration::from_secs(29), window),
            StackCheck::KeepWaiting
        );
        match stack_check(stale, (1, 20), Duration::from_secs(30), window) {
            StackCheck::Failed(msg) => {
                assert!(msg.contains("could not be confirmed"), "{msg}");
                assert!(msg.contains("v1.19.0"), "{msg}");
                assert!(msg.contains("Power-cycle"), "{msg}");
            }
            other => panic!("expected a failure, got {other:?}"),
        }
        match stack_check(None, (1, 20), window, window) {
            StackCheck::Failed(msg) => assert!(msg.contains("No answer"), "{msg}"),
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn line_buffer_keeps_partial_lines() {
        let mut b = LineBuffer::default();
        let mut lines = Vec::new();
        for &byte in b"{\"a\":1}\r\n{\"b\"" {
            lines.extend(b.push(byte));
        }
        assert_eq!(lines, vec!["{\"a\":1}".to_string()]);
        for &byte in b":2}\n" {
            lines.extend(b.push(byte));
        }
        assert_eq!(lines[1], "{\"b\":2}");

        b.push(b'x');
        b.clear();
        assert_eq!(b.push(b'\n'), Some(String::new()));
    }
}
