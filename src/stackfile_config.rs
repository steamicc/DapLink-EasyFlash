use serde::{Deserialize, Serialize};

#[allow(unused)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WirelessStackFile {
    BleHciAdvScan,
    BleHciExt,
    /// Preselected: BLE HCI Layer is the only stack validated on the STeaMi
    /// (v1.20.0, used by both MicroPython and Arduino).
    #[default]
    BleHci,
    BleMac,
    BleLld,
    BleStackFullExt,
    BleStackFull,
    BleStackLight,
    BleThreadDyn,
    BleThreadSta,
    BleZigbeeFfdDyn,
    BleZigbeeFfdSta,
    BleZigbeeRfdDyn,
    BleZigbeeRfdSta,
    Mac802154,
    Phy802154,
    ThreadFtd,
    ThreadMtd,
    ThreadRcp,
    ZigbeeFfd,
    ZigbeeRfd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FusFile {
    FusFor0_5_3,
    Fus1_2_0,
}

/// Version of the newest FUS bundled in `wireless_stack/`
/// (`stm32wb5xxG_FUS_fw.hex`).
pub const BUNDLED_FUS_VERSION: &str = "1.2.0";

/// What to do with the FUS found on the board before installing a
/// wireless stack. Follows the upgrade steps of ST's release notes of the
/// STM32WB coprocessor binaries (STM32CubeWB,
/// `Projects/STM32WB_Copro_Wireless_Binaries/STM32WB5x/Release_Notes.html`):
/// 0.5.3 -> 1.2.0 with the image for 0.5.3, 1.x (x < 2) -> 1.2.0, then
/// 1.2.0 -> 2.x. A FUS is never downgraded, and EasyFlash only installs a
/// wireless stack with FUS 1.2.x.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FusAction {
    /// Flash this bundled FUS, then check the version again.
    Upgrade(FusFile),
    /// The FUS is the newest bundled one (1.2.x).
    UpToDate,
    /// The FUS (2.x) is newer than the bundled one. Never tested with
    /// EasyFlash: stop without deleting the wireless stack.
    Newer,
    /// Not a FUS version known by ST's upgrade steps: do nothing.
    Unsupported,
}

/// `fus_version` is the word read by the operator in the device
/// information table: major, minor and sub version in the three upper
/// bytes (0x01020000 is FUS 1.2.0).
pub fn fus_action(fus_version: u32) -> FusAction {
    let major = (fus_version >> 24) & 0xFF;
    let minor = (fus_version >> 16) & 0xFF;

    match (major, minor) {
        // 0.5.3 is the only FUS 0.x. Anything else (0.0.0 included, which
        // is what an unreadable table gives) must not get the image for
        // 0.5.3.
        (0, 5) => FusAction::Upgrade(FusFile::FusFor0_5_3),
        (1, 0..=1) => FusAction::Upgrade(FusFile::Fus1_2_0),
        (1, 2) => FusAction::UpToDate,
        (2, _) => FusAction::Newer,
        _ => FusAction::Unsupported,
    }
}

impl FusAction {
    /// Message to stop with, before anything is deleted or flashed. `None`
    /// when the process goes on.
    pub fn abort_message(self, fus_version: u32) -> Option<String> {
        let version = fus_version_string(fus_version);
        match self {
            FusAction::Upgrade(_) | FusAction::UpToDate => None,
            FusAction::Newer => Some(format!(
                "FUS v{version} is newer than the bundled FUS v{BUNDLED_FUS_VERSION}. \
                 EasyFlash has not been tested with FUS v2 and stops here: the wireless \
                 stack on the board has not been touched. Update the wireless stack with \
                 STM32CubeProgrammer over USB (ST: with FUS v2.0.0, coprocessor binaries \
                 can only be installed through the USB interface)."
            )),
            FusAction::Unsupported => Some(format!(
                "Unknown FUS version v{version} (0x{fus_version:08X}). Abort."
            )),
        }
    }
}

/// Decision on a VERSION answer in the FUS step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FusRecheck {
    /// Act on `fus_action` of this version.
    Decide,
    /// Read VERSION again: right after a FUS upgrade, the information
    /// table is only refreshed when CPU2 boots, so it can still show the
    /// old FUS (or 0) for a while. Flashing the FUS again on that stale
    /// value must be avoided.
    KeepWaiting,
}

/// `after_fus_upgrade`: this step follows a FUS flash. `elapsed`: time
/// since the first VERSION of this step.
pub fn fus_recheck(
    fus_version: u32,
    after_fus_upgrade: bool,
    elapsed: std::time::Duration,
    window: std::time::Duration,
) -> FusRecheck {
    if !after_fus_upgrade || elapsed >= window {
        return FusRecheck::Decide;
    }
    match fus_action(fus_version) {
        FusAction::Upgrade(_) | FusAction::Unsupported => FusRecheck::KeepWaiting,
        FusAction::UpToDate | FusAction::Newer => FusRecheck::Decide,
    }
}

/// Major and minor version of the bundled wireless stack, as the FUS
/// reports it after the install (`WirelessStackVersion`). Every bundled
/// stack is v1.20.x except BLE LLD (v1.18.0); the
/// `bundled_stack_versions_match_the_hex_files` test reads them from the
/// image footers.
pub const fn expected_stack_version(file: WirelessStackFile) -> (u32, u32) {
    match file {
        WirelessStackFile::BleLld => (1, 18),
        _ => (1, 20),
    }
}

pub fn fus_version_string(fus_version: u32) -> String {
    format!(
        "{}.{}.{}",
        (fus_version >> 24) & 0xFF,
        (fus_version >> 16) & 0xFF,
        (fus_version >> 8) & 0xFF
    )
}

pub const fn fus_config(file: FusFile) -> &'static str {
    match file {
        FusFile::FusFor0_5_3 => "stm32wb5xxG_FUS_fw_for_fus_0_5_3.hex",
        FusFile::Fus1_2_0 => "stm32wb5xxG_FUS_fw.hex",
    }
}

pub const fn wireless_stack_config(file: WirelessStackFile) -> &'static str {
    match file {
        WirelessStackFile::BleHciExt => "stm32wb5xxG_BLE_HCILayer_extended_fw.hex",
        WirelessStackFile::BleHci => "stm32wb5xxG_BLE_HCILayer_fw.hex",
        WirelessStackFile::BleHciAdvScan => "stm32wb5xxG_BLE_HCI_AdvScan_fw.hex",
        WirelessStackFile::BleLld => "stm32wb5xxG_BLE_LLD_fw.hex",
        WirelessStackFile::BleMac => "stm32wb5xxG_BLE_Mac_802_15_4_fw.hex",
        WirelessStackFile::BleStackFullExt => "stm32wb5xxG_BLE_Stack_full_extended_fw.hex",
        WirelessStackFile::BleStackFull => "stm32wb5xxG_BLE_Stack_full_fw.hex",
        WirelessStackFile::BleStackLight => "stm32wb5xxG_BLE_Stack_light_fw.hex",
        WirelessStackFile::BleThreadDyn => "stm32wb5xxG_BLE_Thread_dynamic_fw.hex",
        WirelessStackFile::BleThreadSta => "stm32wb5xxG_BLE_Thread_static_fw.hex",
        WirelessStackFile::BleZigbeeFfdDyn => "stm32wb5xxG_BLE_Zigbee_FFD_dynamic_fw.hex",
        WirelessStackFile::BleZigbeeFfdSta => "stm32wb5xxG_BLE_Zigbee_FFD_static_fw.hex",
        WirelessStackFile::BleZigbeeRfdDyn => "stm32wb5xxG_BLE_Zigbee_RFD_dynamic_fw.hex",
        WirelessStackFile::BleZigbeeRfdSta => "stm32wb5xxG_BLE_Zigbee_RFD_static_fw.hex",
        WirelessStackFile::Mac802154 => "stm32wb5xxG_Mac_802_15_4_fw.hex",
        WirelessStackFile::Phy802154 => "stm32wb5xxG_Phy_802_15_4_fw.hex",
        WirelessStackFile::ThreadFtd => "stm32wb5xxG_Thread_FTD_fw.hex",
        WirelessStackFile::ThreadMtd => "stm32wb5xxG_Thread_MTD_fw.hex",
        WirelessStackFile::ThreadRcp => "stm32wb5xxG_Thread_RCP_fw.hex",
        WirelessStackFile::ZigbeeFfd => "stm32wb5xxG_Zigbee_FFD_fw.hex",
        WirelessStackFile::ZigbeeRfd => "stm32wb5xxG_Zigbee_RFD_fw.hex",
    }
}

impl std::fmt::Display for WirelessStackFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            WirelessStackFile::BleHciAdvScan => "BLE HCI AdvScan",
            WirelessStackFile::BleHciExt => "BLE HCI Layer extended",
            WirelessStackFile::BleHci => "BLE HCI Layer",
            WirelessStackFile::BleMac => "BLE Mac 802.15.4",
            WirelessStackFile::BleLld => "BLE LLD",
            WirelessStackFile::BleStackFullExt => "BLE Stack full extended",
            WirelessStackFile::BleStackFull => "BLE Stack full",
            WirelessStackFile::BleStackLight => "BLE Stack light",
            WirelessStackFile::BleThreadDyn => "BLE Thread dynamic",
            WirelessStackFile::BleThreadSta => "BLE Thread static",
            WirelessStackFile::BleZigbeeFfdDyn => "BLE Zigbee FFD dynamic",
            WirelessStackFile::BleZigbeeFfdSta => "BLE Zigbee FFD static",
            WirelessStackFile::BleZigbeeRfdDyn => "BLE Zigbee RFD dynamic",
            WirelessStackFile::BleZigbeeRfdSta => "BLE Zigbee RFD static",
            WirelessStackFile::Mac802154 => "Mac 802.15.4",
            WirelessStackFile::Phy802154 => "Phy 802.15.4",
            WirelessStackFile::ThreadFtd => "Thread FTD",
            WirelessStackFile::ThreadMtd => "Thread MTD",
            WirelessStackFile::ThreadRcp => "Thread RCP",
            WirelessStackFile::ZigbeeFfd => "Zigbee FFD",
            WirelessStackFile::ZigbeeRfd => "Zigbee RFD",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fus_0_5_3_gets_the_image_for_0_5_3() {
        assert_eq!(
            fus_action(0x0005_0300),
            FusAction::Upgrade(FusFile::FusFor0_5_3)
        );
    }

    #[test]
    fn fus_1_0_and_1_1_get_fus_1_2_0() {
        for version in [0x0100_0000, 0x0100_0200, 0x0101_0000, 0x0101_0100] {
            assert_eq!(
                fus_action(version),
                FusAction::Upgrade(FusFile::Fus1_2_0),
                "{}",
                fus_version_string(version)
            );
        }
    }

    #[test]
    fn fus_1_2_0_is_up_to_date() {
        assert_eq!(fus_action(0x0102_0000), FusAction::UpToDate);
    }

    #[test]
    fn fus_2_x_is_newer_and_aborts() {
        for version in [0x0200_0000, 0x0201_0000, 0x0202_0000, 0x0209_0100] {
            assert_eq!(
                fus_action(version),
                FusAction::Newer,
                "{}",
                fus_version_string(version)
            );
            let msg = fus_action(version).abort_message(version).unwrap();
            assert!(msg.contains("STM32CubeProgrammer"), "{msg}");
            assert!(msg.contains("USB"), "{msg}");
        }
    }

    #[test]
    fn only_fus_upgrade_and_up_to_date_go_on() {
        assert_eq!(fus_action(0x0005_0300).abort_message(0x0005_0300), None);
        assert_eq!(fus_action(0x0101_0000).abort_message(0x0101_0000), None);
        assert_eq!(fus_action(0x0102_0000).abort_message(0x0102_0000), None);
        let msg = fus_action(0x0300_0000).abort_message(0x0300_0000).unwrap();
        assert!(msg.contains("v3.0.0"), "{msg}");
    }

    #[test]
    fn stale_fus_version_after_an_upgrade_is_read_again() {
        use std::time::Duration;
        let window = Duration::from_secs(30);
        let t = Duration::from_secs;
        // First pass (no FUS flashed yet): decide at once.
        assert_eq!(
            fus_recheck(0x0101_0000, false, t(0), window),
            FusRecheck::Decide
        );
        // Right after a FUS upgrade: old version or 0 -> read again.
        assert_eq!(
            fus_recheck(0x0101_0000, true, t(0), window),
            FusRecheck::KeepWaiting
        );
        assert_eq!(
            fus_recheck(0x0000_0000, true, t(10), window),
            FusRecheck::KeepWaiting
        );
        // Then the new version shows up.
        assert_eq!(
            fus_recheck(0x0102_0000, true, t(12), window),
            FusRecheck::Decide
        );
        // Still old at the end of the window: decide (flash again, at most
        // MAX_FUS_UPGRADE_ATTEMPTS times).
        assert_eq!(
            fus_recheck(0x0101_0000, true, t(30), window),
            FusRecheck::Decide
        );
    }

    /// Reads an Intel HEX file of `wireless_stack/` into (address, bytes).
    fn load_hex(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("wireless_stack")
            .join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        let mut data = std::collections::BTreeMap::new();
        let mut base = 0u32;
        for line in text.lines() {
            let bytes: Vec<u8> = (1..line.trim().len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&line[i..i + 2], 16).unwrap())
                .collect();
            let (len, addr, kind) = (
                bytes[0] as usize,
                u32::from(bytes[1]) << 8 | u32::from(bytes[2]),
                bytes[3],
            );
            match kind {
                0 => {
                    for (i, b) in bytes[4..4 + len].iter().enumerate() {
                        data.insert(base + addr + i as u32, *b);
                    }
                }
                4 => base = (u32::from(bytes[4]) << 8 | u32::from(bytes[5])) << 16,
                _ => {}
            }
        }
        let (lo, hi) = (*data.keys().next().unwrap(), *data.keys().last().unwrap());
        (lo..=hi).map(|a| *data.get(&a).unwrap_or(&0xFF)).collect()
    }

    #[test]
    fn bundled_stack_versions_match_the_hex_files() {
        // The image footer holds the stack version 92 bytes before the end
        // of the image (same encoding as WirelessStackVersion).
        for file in crate::ui::tab_wireless_stack::ALL_STACK {
            let image = load_hex(wireless_stack_config(file));
            let at = image.len() - 92;
            let word = u32::from_le_bytes(image[at..at + 4].try_into().unwrap());
            assert_eq!(
                ((word >> 24) & 0xFF, (word >> 16) & 0xFF),
                expected_stack_version(file),
                "{file} (0x{word:08X})"
            );
        }
    }

    #[test]
    fn unknown_fus_versions_are_unsupported() {
        // 0.0.0 (unreadable table), another 0.x, a 1.x that ST never
        // released, and a future major version.
        for version in [
            0x0000_0000,
            0x0004_0000,
            0x0103_0000,
            0x0300_0000,
            0xFFFF_FFFF,
        ] {
            assert_eq!(
                fus_action(version),
                FusAction::Unsupported,
                "{}",
                fus_version_string(version)
            );
        }
    }

    #[test]
    fn formats_fus_versions() {
        assert_eq!(fus_version_string(0x0005_0300), "0.5.3");
        assert_eq!(fus_version_string(0x0102_0000), "1.2.0");
        assert_eq!(fus_version_string(0x0202_0000), "2.2.0");
    }

    #[test]
    fn default_stack_is_ble_hci_layer() {
        assert_eq!(WirelessStackFile::default(), WirelessStackFile::BleHci);
        assert_eq!(
            wireless_stack_config(WirelessStackFile::default()),
            "stm32wb5xxG_BLE_HCILayer_fw.hex"
        );
    }
}
