use serde::Deserialize;

#[allow(unused)]
#[derive(Debug, Default, Clone, Deserialize)]
pub struct OperatorVersionResult {
    pub status: u32,
    /// 1 when the FUS runs, 0 when the wireless stack runs. Absent from the
    /// operator shipped up to v1.4.2, where `fus_version` 0 is the only sign
    /// that the stack runs. The present operator keeps that 0 as well.
    #[serde(default)]
    pub table_valid: Option<u32>,
    pub fus_version: u32,
    pub copro_fw_version: String,
    pub ws_version: u32,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct OperatorResult {
    /// `"Upgrade"` for the acknowledgement of the UPGRADE command,
    /// `"Upgrade(status)"` for the FUS states the operator prints after it,
    /// `"Status"` for the answer to STATUS, `"Delete"` for the answer to
    /// DELETE. The operator shipped up to v1.4.2 spells the key `"command "`
    /// in that last one.
    #[serde(default, alias = "command ")]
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
        0x12 => "FUS_BUSY => There is an operation already ongoing",
        0xFE => "FUS_STATE_NOT_RUNNING => The FUS is not running (the wireless stack runs on CPU2)",
        0xFF => "FUS_STATE_ERR_UNKNOWN",
        _ => "Unknown code"
    }
}

/// `command` of the answer to STATUS: its `status` is the FUS state.
pub const STATUS_COMMAND: &str = "Status";
/// `command` of the answer to DELETE: its `status` says whether the FUS
/// accepted the command (see `delete_status_string`), it is not a FUS state.
pub const DELETE_COMMAND: &str = "Delete";

/// Meaning of the `status` of the DELETE answer (AN5185 Rev 15, table 14).
pub fn delete_status_string(status: u32) -> &'static str {
    match status {
        0x00 => "operation started",
        0x01 => "fail",
        0xFF => "command not supported: the wireless stack, not the FUS, answered",
        _ => "not defined by ST",
    }
}

/// No wireless stack in the "wireless stack version" of the FUS table:
/// 0xFFFFFFFF in AN5185 (table 9), 0 on the STeaMi V1c (FUS 1.2.0).
pub fn is_no_stack(ws_version: u32) -> bool {
    matches!(ws_version, 0 | 0xFFFF_FFFF)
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

/// Major and minor of the `copro_fw_version` text of VERSION ("1.20.0"),
/// which the operator gets from `SHCI_GetWirelessFwInfo`.
pub fn parse_copro_version(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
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

        // Operator shipped up to v1.4.2, then the present one.
        for json in [
            r#"{"command ": "Delete", "status": 1}"#,
            r#"{"command": "Delete", "status": 1}"#,
        ] {
            let delete = line(json);
            assert_eq!(delete.command.as_deref(), Some(DELETE_COMMAND));
            assert_eq!(delete.status, 1);
        }
    }

    /// The replies that fus-operator/tests/run.sh checks on the C++ side.
    #[test]
    fn parses_every_reply_of_the_present_operator() {
        let mut versions = Vec::new();
        let mut commands = Vec::new();
        for reply in include_str!("../fus-operator/tests/replies.txt").lines() {
            match serde_json::from_str::<OperatorVersionResult>(reply) {
                Ok(v) => versions.push((v.table_valid, v.fus_version, v.ws_version)),
                Err(_) => commands.push(line(reply).command.unwrap()),
            }
        }
        assert_eq!(commands, ["Delete", "Delete", "Status", "Status"]);
        assert_eq!(
            versions,
            [
                (Some(1), 0x0102_0000, 0x0114_0002),
                (Some(1), 0x0102_0000, 0xFFFF_FFFF),
                (Some(0), 0, 0),
            ]
        );
    }

    #[test]
    fn version_of_the_older_operator_has_no_table_valid() {
        let v: OperatorVersionResult = serde_json::from_str(
            r#"{"command": "Version", "status": 0, "fus_version": 0, "copro_fw_version": "1.20.0", "ws_version": 118292500}"#,
        )
        .unwrap();
        assert_eq!((v.table_valid, v.fus_version), (None, 0));
    }

    #[test]
    fn no_stack_values() {
        assert!(is_no_stack(0));
        assert!(is_no_stack(0xFFFF_FFFF));
        assert!(!is_no_stack(0x0114_0002));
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
    fn parses_copro_versions() {
        assert_eq!(parse_copro_version("1.20.0"), Some((1, 20)));
        assert_eq!(parse_copro_version("1.18.0"), Some((1, 18)));
        assert_eq!(parse_copro_version("garbage"), None);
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

        assert_eq!(b.push(b'\n'), Some(String::new()));
    }
}
