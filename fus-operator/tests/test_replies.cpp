// Prints the operator replies for known device information tables. run.sh
// compares them with replies.txt, which the Rust tests of EasyFlash parse too.

#include <cstring>
#include <initializer_list>

#include "../samples/Peripherals/FUS_WS_Operator/FUS_Replies.h"

namespace {

struct Table {
    uint8_t bytes[42] = {};

    void word(size_t offset, uint32_t value)
    {
        for (size_t i = 0; i < 4; i++) bytes[offset + i] = (value >> (8 * i)) & 0xFF;
    }

    fus::DeviceInfo read() const
    {
        uint32_t words[fus::DEVICE_INFO_TABLE_WORDS];
        memcpy(words, bytes, sizeof(words));
        return fus::read_device_info(words);
    }
};

// Offsets of AN5185, table 9. Every byte of the state word is different, so
// that a swap shows.
Table fus_table(uint32_t stack_version)
{
    Table t;
    t.word(0x00, 0xA94656B9);
    t.bytes[0x04] = 0xEE;  // reserved
    t.bytes[0x05] = 3;     // last FUS active state: service
    t.bytes[0x06] = 1;     // last wireless stack state: running
    t.bytes[0x07] = 2;     // current wireless stack type: Thread
    t.word(0x08, 0x11111111);
    t.word(0x0C, 0x01020000);
    t.word(0x10, 0x22222222);
    t.word(0x14, stack_version);
    return t;
}

// MB_DeviceInfoTable_t: what the running wireless stack puts there.
Table stack_table()
{
    Table t;
    t.word(0x00, 0x01000000);  // safe boot version
    t.word(0x04, 0x01020000);  // FUS version
    t.word(0x08, 0x33333333);  // FUS memory size
    t.word(0x0C, 0x44444444);  // FUS info
    t.word(0x10, 0x01140002);  // wireless stack version
    t.word(0x14, 0x070D0014);  // wireless stack memory size
    return t;
}

}  // namespace

int main()
{
    char reply[256];

    for (unsigned status : {0U, 1U}) {
        fus::format_delete(reply, sizeof(reply), status);
        puts(reply);
    }

    for (const Table& t : {fus_table(0x01140002), stack_table()}) {
        fus::format_status(reply, sizeof(reply), 0, t.read());
        puts(reply);
    }

    fus::format_version(reply, sizeof(reply), fus_table(0x01140002).read(), 1, 20, 0);
    puts(reply);
    fus::format_version(reply, sizeof(reply), fus_table(0xFFFFFFFF).read(), 255, 255, 255);
    puts(reply);
    fus::format_version(reply, sizeof(reply), stack_table().read(), 1, 20, 0);
    puts(reply);

    return 0;
}
