#pragma once

// Decoding of the FUS device information table and text of the operator
// replies. No CODAL nor ST header here, so that it also builds on a PC
// (fus-operator/tests).

#include <cstddef>
#include <cstdint>
#include <cstdio>

namespace fus {

// "Device information table", AN5185 Rev 15, table 9. The same fields as
// MB_FUS_DeviceInfoTable_t in mbox_def.h, up to the wireless stack version.
constexpr uint32_t DEVICE_INFO_TABLE_VALID = 0xA94656B9;
constexpr size_t DEVICE_INFO_TABLE_WORDS   = 6;

struct DeviceInfo {
    // False when CPU2 runs the wireless stack: it then uses another table at
    // the same address, and all the fields below stay at 0.
    bool valid                        = false;
    uint8_t last_fus_active_state     = 0;
    uint8_t last_wireless_stack_state = 0;
    uint8_t wireless_stack_type       = 0;
    uint32_t fus_version              = 0;
    uint32_t wireless_stack_version   = 0;
};

inline DeviceInfo read_device_info(const volatile uint32_t* table)
{
    DeviceInfo info;

    info.valid = table[0] == DEVICE_INFO_TABLE_VALID;
    if (!info.valid) {
        return info;
    }

    // Little endian: byte 0 (offset 0x04) is reserved.
    const uint32_t states          = table[1];
    info.last_fus_active_state     = (states >> 8) & 0xFF;
    info.last_wireless_stack_state = (states >> 16) & 0xFF;
    info.wireless_stack_type       = (states >> 24) & 0xFF;
    info.fus_version               = table[3];
    info.wireless_stack_version    = table[5];

    return info;
}

inline int format_delete(char* out, size_t size, unsigned status)
{
    return snprintf(out, size, R"({"command": "Delete", "status": %u})", status);
}

inline int format_status(char* out, size_t size, unsigned status, const DeviceInfo& info)
{
    return snprintf(
        out, size,
        R"({"command": "Status", "status": %u, "table_valid": %u, "last_fus_status": %u, "last_ws_status": %u, "current_ws": %u})",
        status, info.valid ? 1U : 0U, (unsigned)info.last_fus_active_state, (unsigned)info.last_wireless_stack_state,
        (unsigned)info.wireless_stack_type);
}

inline int format_version(char* out, size_t size, const DeviceInfo& info, unsigned major, unsigned minor, unsigned sub)
{
    return snprintf(
        out, size,
        R"({"command": "Version", "status": 0, "table_valid": %u, "fus_version": %u, "copro_fw_version": "%u.%u.%u", "ws_version": %u})",
        info.valid ? 1U : 0U, (unsigned)info.fus_version, major, minor, sub, (unsigned)info.wireless_stack_version);
}

}  // namespace fus
