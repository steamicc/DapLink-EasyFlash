#include "FUS_WS_Operator.h"

#include <cstdio>
#include <string>

#include "FUS_Replies.h"
#include "HCI_SharedMemory.h"
#include "shci.h"
#include "stm32_def.h"

using namespace std;
using namespace codal;

bool click_button(codal::STM32Pin& btn)
{
    if (btn.getDigitalValue() == 0) {
        while (btn.getDigitalValue() == 0);

        return true;
    }

    return false;
}

void FUS_WS_Operator(STeaMi& steami)
{
    // Start CRC clock for FUS
    __HAL_RCC_CRC_CLK_ENABLE();

    steami.serial.init(115'200);
    HCI_SharedMemory hci;
    hci.init();

    LL_PWR_EnableBootC2();

    const auto* device_info_table = reinterpret_cast<const volatile uint32_t*>(*((uint32_t*)0x20030000));
    char reply[256];

    while (true) {
        ManagedString str = steami.serial.readUntil("\n", ASYNC);

        if (str.length() > 0) {
            string command(str.toCharArray(), str.length());
            for (auto& c : command) c = toupper(c);

            if (command == "DELETE") {
                fus::format_delete(reply, sizeof(reply), SHCI_C2_FUS_FwDelete());
                printf("%s\n", reply);
            }

            if (command == "RESET") {
                target_reset();
            }

            if (command == "START") {
                printf(R"({"command": "Start", "status": %u})", SHCI_C2_FUS_StartWs());
                printf("\n");
            }

            if (command == "STATUS") {
                SHCI_FUS_GetState_ErrorCode_t error_get_state;
                uint8_t status = SHCI_C2_FUS_GetState(&error_get_state);

                if (status != 0) {
                    printf(R"({"command": "Status", "status": %u, "error": %u})", status, error_get_state);
                    printf("\n");
                    continue;
                }

                fus::format_status(reply, sizeof(reply), status, fus::read_device_info(device_info_table));
                printf("%s\n", reply);
            }

            if (command == "UPGRADE") {
                uint8_t status = 0xFF;
                SHCI_FUS_GetState_ErrorCode_t error_get_state;
                printf(R"({"command": "Upgrade", "status": %u})", SHCI_C2_FUS_FwUpgrade(0, 0));
                printf("\n");
                while (status != 0) {
                    status = SHCI_C2_FUS_GetState(&error_get_state);
                    printf(R"#({"command": "Upgrade(status)", "status": %u, "error": %u})#", status, error_get_state);
                    printf("\n");
                    target_wait(100);
                }
            }

            if (command == "VERSION") {
                WirelessFwInfo_t p_wireless_info;
                SHCI_GetWirelessFwInfo(&p_wireless_info);
                fus::format_version(reply, sizeof(reply), fus::read_device_info(device_info_table),
                                    p_wireless_info.VersionMajor, p_wireless_info.VersionMinor,
                                    p_wireless_info.VersionSub);
                printf("%s\n", reply);
            }

            if (command == "HELP") {
                printf(
                    "Available commands (case insensitive):\n"
                    "\tDELETE\tDelete WS firmware\n"
                    "\tRESET\tReset target\n"
                    "\tSTART\tStart WS\n"
                    "\tSTATUS\tCall FUS GetState and read head of Device Information table\n"
                    "\tUPGRADE\tCall FUS Firmware Upgrade\n"
                    "\tVERSION\tGet FUS & WS versions\n"
                    "\n\tHELP\tShow this help\n");
            }
        }
    }
}
