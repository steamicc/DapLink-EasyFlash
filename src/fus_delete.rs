//! Deletes the wireless stack and checks that it is gone before anything
//! writes to the flash.
//!
//! What AN5185 (Rev 15) says:
//! - DELETE answers 0 (operation started) or 1 (fail), and nothing at all
//!   when the FUS resets the chip before answering (section 2.1);
//! - the FUS resets the chip several times while it deletes. The end is
//!   FUS_STATE_IDLE, read with STATUS (section 2.2);
//! - the flash must not be written during the deletion (section 1.5);
//! - without a stack to delete, the FUS reports IMG_NOT_FOUND, and the
//!   stack version of its table is empty (table 9).
//!
//! What the STeaMi V1c showed (FUS 1.2.0): the first DELETE got no answer,
//! and one sent again about 4 s later answered 1 on every successful install,
//! with or without a stack. So the answer to DELETE proves nothing by itself:
//! the proof is an idle FUS whose table shows no stack any more.
//!
//! STATUS may be sent here, unlike after UPGRADE: there is no new stack to
//! disturb, and CPU2 must stay on the FUS for the install that follows.

use std::time::Duration;

use crate::{
    fus_upgrade::{classify_version, OperatorIo, VersionSeen, VERSION_CMD},
    log_entries::LogType,
    operator_tool::{
        delete_status_string, fus_state, is_fus_failure_code, is_no_stack, operator_error_string,
        upgrade_status_string, FusState, OperatorResult, OperatorVersionResult, DELETE_COMMAND,
        STATUS_COMMAND,
    },
    stackfile_config::fus_version_string,
};

pub const DELETE_CMD: &[u8] = b"DELETE\n";
pub const STATUS_CMD: &[u8] = b"STATUS\n";

/// "Nothing to delete" after a DELETE (AN5185, section 2.2).
const FUS_STATE_IMG_NOT_FOUND: u32 = 0x01;

/// How long one command waits for its answer.
const ANSWER_WAIT: Duration = Duration::from_secs(3);
/// Pause between two checks of the FUS.
const CHECK_INTERVAL: Duration = Duration::from_secs(1);
/// Pause between two reads of an empty serial port.
const POLL_PAUSE: Duration = Duration::from_millis(50);
/// The table can be refreshed just before a reset by the FUS: an idle FUS
/// without a stack must be read twice in a row.
const GONE_CHECKS: u32 = 2;
/// DELETE is sent again when the FUS is idle with the stack still installed,
/// read this many times in a row...
const STILL_THERE_CHECKS: u32 = 3;
/// ... and not sooner than this after the previous DELETE.
const RESEND_AFTER: Duration = Duration::from_secs(8);
const MAX_DELETES: u32 = 3;
/// Upper bound of the whole deletion.
pub const DELETE_TIMEOUT: Duration = Duration::from_secs(90);

/// Sends a command and waits for the line that `accept` recognises. Earlier
/// lines are dropped first: a late answer must not pass for this one.
async fn ask<I: OperatorIo, T>(
    io: &mut I,
    cmd: &[u8],
    accept: impl Fn(&str) -> Option<T>,
) -> Result<Option<T>, String> {
    while io.poll_line()?.is_some() {}
    io.send(cmd)?;
    let sent = io.elapsed();
    while io.elapsed() - sent < ANSWER_WAIT {
        match io.poll_line()? {
            Some(line) => {
                if let Some(answer) = accept(&line) {
                    return Ok(Some(answer));
                }
            }
            None => io.sleep(POLL_PAUSE).await,
        }
    }
    Ok(None)
}

fn answer_to(command: &'static str) -> impl Fn(&str) -> Option<OperatorResult> {
    move |line| {
        serde_json::from_str::<OperatorResult>(line)
            .ok()
            .filter(|r| r.command.as_deref() == Some(command))
    }
}

/// What one STATUS, and VERSION when the FUS is idle, say of the deletion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    /// The FUS is idle and its table shows no stack.
    Gone,
    /// The FUS is idle and its table shows this stack.
    StillThere(u32),
    /// The FUS reports this error code.
    Failed(u32),
    /// Ongoing, resetting, or the wireless stack answered.
    NotYet,
}

async fn check<I: OperatorIo>(io: &mut I, last_logged: &mut Option<u32>) -> Result<Check, String> {
    let Some(state) = ask(io, STATUS_CMD, answer_to(STATUS_COMMAND)).await? else {
        return Ok(Check::NotYet);
    };
    if *last_logged != Some(state.status) {
        io.log(LogType::Info(format!(
            "[delete] {}s  |  FUS state: {} ({})",
            io.elapsed().as_secs(),
            state.status,
            upgrade_status_string(state.status)
        )))
        .await;
        *last_logged = Some(state.status);
    }

    // The error byte only means something when the state is 0xFF.
    let error = state.error.unwrap_or(0);
    match fus_state(state.status) {
        FusState::Idle => {}
        FusState::Error if error == FUS_STATE_IMG_NOT_FOUND => {}
        FusState::Error if is_fus_failure_code(error) => return Ok(Check::Failed(error)),
        _ => return Ok(Check::NotYet),
    }

    let version = ask(io, VERSION_CMD, |line| {
        serde_json::from_str::<OperatorVersionResult>(line).ok()
    })
    .await?;
    Ok(match version.as_ref().map(classify_version) {
        Some(VersionSeen::Fus { ws_version, .. }) if is_no_stack(ws_version) => Check::Gone,
        Some(VersionSeen::Fus { ws_version, .. }) => Check::StillThere(ws_version),
        Some(VersionSeen::StackRunning { .. }) | None => Check::NotYet,
    })
}

/// Sends DELETE and returns once the FUS is idle and shows no wireless
/// stack (see the module documentation).
pub(crate) async fn run_delete<I: OperatorIo>(io: &mut I) -> Result<(), String> {
    let mut last_logged = None;

    for sends in 1..=MAX_DELETES {
        let sent_at = io.elapsed();
        let answer = ask(io, DELETE_CMD, answer_to(DELETE_COMMAND))
            .await?
            .map(|a| a.status);
        let answer_text = match answer {
            Some(status) => format!("{status} ({})", delete_status_string(status)),
            None => "none".to_string(),
        };
        io.log(LogType::Info(match answer {
            Some(_) => format!("[delete] answer to DELETE: {answer_text}"),
            None => "[delete] no answer to DELETE: expected when the FUS resets the board to \
                     delete the stack."
                .to_string(),
        }))
        .await;

        let mut previous = None;
        let mut in_a_row = 0;
        loop {
            if io.elapsed() >= DELETE_TIMEOUT {
                return Err(format!(
                    "The end of the deletion could not be confirmed within {} s: the new \
                     wireless stack was not written. Do not unplug the board: wait one minute, \
                     then start again.",
                    DELETE_TIMEOUT.as_secs()
                ));
            }

            let seen = check(io, &mut last_logged).await?;
            in_a_row = if previous == Some(seen) {
                in_a_row + 1
            } else {
                1
            };
            previous = Some(seen);

            match seen {
                Check::Gone if in_a_row >= GONE_CHECKS => {
                    io.log(LogType::Info(format!(
                        "[delete] {}s  |  the FUS is idle and reports no wireless stack.",
                        io.elapsed().as_secs()
                    )))
                    .await;
                    return Ok(());
                }
                Check::Failed(error) if in_a_row >= 2 => {
                    return Err(format!(
                        "The FUS reported an error during the deletion (read twice): {}. The \
                         new wireless stack was not written.",
                        operator_error_string(error)
                    ));
                }
                Check::StillThere(stack)
                    if in_a_row >= STILL_THERE_CHECKS && io.elapsed() - sent_at >= RESEND_AFTER =>
                {
                    if sends == MAX_DELETES {
                        return Err(format!(
                            "The FUS still reports wireless stack v{} after {MAX_DELETES} DELETE \
                             commands (last answer: {answer_text}). The new wireless stack was \
                             not written. Power-cycle the board, then start again.",
                            fus_version_string(stack)
                        ));
                    }
                    io.log(LogType::Info(format!(
                        "[delete] {}s  |  wireless stack v{} still installed: sending DELETE again.",
                        io.elapsed().as_secs(),
                        fus_version_string(stack)
                    )))
                    .await;
                    break;
                }
                _ => {}
            }
            io.sleep(CHECK_INTERVAL).await;
        }
    }
    unreachable!("the last DELETE returns from the loop")
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use super::*;
    use crate::fus_upgrade::tests::FakeBoard;

    const IDLE: &str = r#"{"command": "Status", "status": 0, "last_fus_status": 0, "last_ws_status": 0, "current_ws": 1}"#;
    const SERVICE: &str = r#"{"command": "Status", "status": 49, "error": 1}"#;
    const NOT_FOUND: &str = r#"{"command": "Status", "status": 255, "error": 1}"#;
    const STACK_RUNS: &str = r#"{"command": "Status", "status": 255, "error": 254}"#;
    const ERASE_ERROR: &str = r#"{"command": "Status", "status": 255, "error": 6}"#;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn secs(v: u64) -> Duration {
        Duration::from_secs(v)
    }

    fn delete_answer(status: u32) -> Vec<(Duration, String)> {
        vec![(
            ms(100),
            format!(r#"{{"command": "Delete", "status": {status}}}"#),
        )]
    }

    fn version(ws_version: u32) -> Vec<(Duration, String)> {
        vec![(
            ms(10),
            format!(
                r#"{{"command": "Version", "status": 0, "fus_version": 16908288, "copro_fw_version": "1.20.0", "ws_version": {ws_version}}}"#
            ),
        )]
    }

    fn reply(line: &str) -> Vec<(Duration, String)> {
        vec![(ms(10), line.to_string())]
    }

    const STACK_1_20: u32 = 0x0114_0002;

    fn run(board: &mut FakeBoard) -> Result<(), String> {
        async_io::block_on(run_delete(board))
    }

    #[test]
    fn accepted_delete_is_followed_to_the_end() {
        // Accepted, then ongoing for 6 s: success only after that.
        let mut board = FakeBoard::new(|cmd, now| match cmd {
            "DELETE" => delete_answer(0),
            "STATUS" if now < secs(6) => reply(SERVICE),
            "STATUS" => reply(IDLE),
            "VERSION" if now < secs(6) => version(STACK_1_20),
            "VERSION" => version(0),
            _ => vec![],
        });
        assert_eq!(run(&mut board), Ok(()));
        assert_eq!(board.sent("DELETE"), 1);
        assert!(board.now >= secs(6), "{:?}", board.now);
    }

    #[test]
    fn answer_lost_in_the_resets_is_not_a_failure() {
        // The V1c: silence for 4 s, then ongoing, then idle without a stack.
        // No warning for the user.
        let mut board = FakeBoard::new(|cmd, now| match cmd {
            "STATUS" if now < secs(4) => vec![],
            "STATUS" if now < secs(6) => reply(SERVICE),
            "STATUS" => reply(IDLE),
            "VERSION" if now >= secs(6) => version(0),
            _ => vec![],
        });
        assert_eq!(run(&mut board), Ok(()));
        assert_eq!(board.sent("DELETE"), 1);
        assert!(
            !board
                .logs
                .iter()
                .any(|l| l.contains("Warning") || l.contains("Error")),
            "{:?}",
            board.logs
        );
    }

    #[test]
    fn fail_answer_without_a_stack_is_a_success() {
        // Nothing to delete. 0xFFFFFFFF is ST's "no stack".
        for state in [IDLE, NOT_FOUND] {
            let mut board = FakeBoard::new(move |cmd, _| match cmd {
                "DELETE" => delete_answer(1),
                "STATUS" => reply(state),
                "VERSION" => version(0xFFFF_FFFF),
                _ => vec![],
            });
            assert_eq!(run(&mut board), Ok(()), "{state}");
            assert_eq!(board.sent("DELETE"), 1);
        }
    }

    #[test]
    fn fail_answer_with_the_stack_still_there_is_an_error() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "DELETE" => delete_answer(1),
            "STATUS" => reply(IDLE),
            "VERSION" => version(STACK_1_20),
            _ => vec![],
        });
        let err = run(&mut board).unwrap_err();
        assert!(err.contains("1.20.0"), "{err}");
        assert!(err.contains("fail"), "{err}");
        assert_eq!(board.sent("DELETE"), MAX_DELETES as usize);
        assert!(board.now < DELETE_TIMEOUT, "{:?}", board.now);
    }

    #[test]
    fn delete_lost_before_the_fus_is_sent_again() {
        let deletes = Rc::new(Cell::new(0));
        let d = deletes.clone();
        let mut board = FakeBoard::new(move |cmd, _| match cmd {
            "DELETE" => {
                d.set(d.get() + 1);
                if d.get() == 1 {
                    vec![]
                } else {
                    delete_answer(0)
                }
            }
            "STATUS" => reply(IDLE),
            "VERSION" if d.get() < 2 => version(STACK_1_20),
            "VERSION" => version(0),
            _ => vec![],
        });
        assert_eq!(run(&mut board), Ok(()));
        assert_eq!(deletes.get(), 2);
        assert!(board.now >= RESEND_AFTER, "{:?}", board.now);
    }

    #[test]
    fn older_operator_is_understood() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "DELETE" => reply(r#"{"command ": "Delete", "status": 0}"#),
            "STATUS" => reply(IDLE),
            "VERSION" => version(0),
            _ => vec![],
        });
        assert_eq!(run(&mut board), Ok(()));
        assert!(
            board.logs.iter().any(|l| l.contains("operation started")),
            "{:?}",
            board.logs
        );
    }

    #[test]
    fn fus_error_read_twice_fails() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "DELETE" => delete_answer(0),
            "STATUS" => reply(ERASE_ERROR),
            "VERSION" => version(STACK_1_20),
            _ => vec![],
        });
        let err = run(&mut board).unwrap_err();
        assert!(err.contains("ERSERROR"), "{err}");
    }

    #[test]
    fn running_stack_never_counts_as_deleted() {
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "DELETE" => delete_answer(255),
            "STATUS" => reply(STACK_RUNS),
            "VERSION" => reply(
                r#"{"command": "Version", "status": 0, "table_valid": 0, "fus_version": 0, "copro_fw_version": "1.20.0", "ws_version": 0}"#,
            ),
            _ => vec![],
        });
        assert!(run(&mut board).is_err());
    }

    #[test]
    fn zeroed_table_never_counts_as_deleted() {
        // Right after a reset, before CPU2 fills its table.
        let mut board = FakeBoard::new(|cmd, _| match cmd {
            "DELETE" => delete_answer(0),
            "STATUS" => reply(IDLE),
            "VERSION" => reply(
                r#"{"command": "Version", "status": 0, "fus_version": 0, "copro_fw_version": "0.0.0", "ws_version": 0}"#,
            ),
            _ => vec![],
        });
        assert!(run(&mut board).is_err());
    }

    #[test]
    fn silent_or_endless_deletion_fails_within_the_time_bound() {
        for state in ["", SERVICE] {
            let mut board = FakeBoard::new(move |cmd, _| match cmd {
                "STATUS" if !state.is_empty() => reply(state),
                _ => vec![],
            });
            let err = run(&mut board).unwrap_err();
            assert!(err.contains("Do not unplug"), "{err}");
            assert!(board.now >= DELETE_TIMEOUT, "{:?}", board.now);
            assert!(board.now < DELETE_TIMEOUT + secs(10), "{:?}", board.now);
        }
    }
}
