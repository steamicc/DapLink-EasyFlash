# FUS operator (`wb55_operator.hex`)

The Wireless Stack tab of EasyFlash does not talk to the STM32WB55 FUS directly. It first flashes a small CODAL program, the **operator**, on the STM32WB55. The operator reads one command per line on the serial port (115200 baud) and answers with one JSON line. It is not the operator from STMicroelectronics.

EasyFlash uses two files from [`wireless_stack/`](../wireless_stack):

| File | Used for |
|------|----------|
| `wb55_operator.hex` | Flashed alone (step "Flash operator"), then EasyFlash sends `VERSION`, `STATUS`, `DELETE` and `UPGRADE`. |
| `wb55_operator_no_end.hex` | The same file without its last line (the Intel HEX end-of-file record `:00000001FF`). EasyFlash puts it in front of the FUS or wireless stack file to build `merge.hex`, so that OpenOCD flashes both in one go. |

Both files are in this repository and in the release archives. EasyFlash does not download anything at run time.

This folder holds the sources of the operator, so that it can be read and rebuilt without any other STeaMi repository.

## Commands

| Command | Action | Answer |
|---------|--------|--------|
| `VERSION` | Reads the FUS and wireless stack versions | `{"command": "Version", "status": 0, "table_valid": …, "fus_version": …, "copro_fw_version": "x.y.z", "ws_version": …}` |
| `STATUS` | Calls `SHCI_C2_FUS_GetState` and reads the head of the device information table | `{"command": "Status", "status": 0, "table_valid": …, "last_fus_status": …, "last_ws_status": …, "current_ws": …}`, or `{"command": "Status", "status": …, "error": …}` when the state is not 0 |
| `DELETE` | Calls `SHCI_C2_FUS_FwDelete` (deletes the wireless stack) | `{"command": "Delete", "status": …}` |
| `UPGRADE` | Calls `SHCI_C2_FUS_FwUpgrade`, then polls `SHCI_C2_FUS_GetState` every 100 ms until it returns 0 | `{"command": "Upgrade", …}` then `{"command": "Upgrade(status)", …}` lines |
| `START` | Calls `SHCI_C2_FUS_StartWs` | `{"command": "Start", "status": …}` |
| `RESET` | Resets the STM32WB55 | none |
| `HELP` | Prints the list of commands | text |

Commands are case insensitive.

The values come from the device information table of the FUS (AN5185 Rev 15, table 9):

- `table_valid`: 1 when the table holds the FUS marker `0xA94656B9`, so when the FUS runs. 0 when the wireless stack runs: the other values of the table (`fus_version`, `ws_version`, `last_fus_status`, `last_ws_status`, `current_ws`) are then 0. `copro_fw_version` is right in both cases.
- `last_fus_status`: last FUS active state (0 idle, 1 stack upgrade, 2 FUS upgrade, 3 service, 4 stack running, 255 error).
- `last_ws_status`: last wireless stack state (0 not started, 1 running, 255 error).
- `current_ws`: type of the wireless stack (0 none, 1 Bluetooth Low Energy, 2 and 3 Thread, others in the ST documentation of the stacks).
- `ws_version`: 0xFFFFFFFF without a stack in the documentation of ST, 0 on the STeaMi V1c.

The `status` of `DELETE` is 0 (operation started) or 1 (fail, also when there is no stack to delete). The FUS resets the board while it deletes, so the answer can be lost: EasyFlash checks the end of the deletion with `STATUS` and `VERSION`.

## Compatibility with EasyFlash

The release archives contain EasyFlash and the operator of the same version. Every other pair still works:

| EasyFlash | Operator up to v1.4.2 | Operator after v1.4.2 |
|-----------|-----------------------|-----------------------|
| Up to v1.4.2 | Works, but does not check the deletion | Works, but does not check the deletion |
| After v1.4.2 | Works, and checks the deletion | Works, and checks the deletion |

The operator up to v1.4.2 has no `table_valid`, spells the key of the `DELETE` answer `"command "`, and prints wrong values for `last_fus_status`, `last_ws_status` and `current_ws`: read these three only when `table_valid` is there. EasyFlash does not use them.

## Tests

`tests/run.sh` builds the decoding of the table and the text of the answers (`FUS_Replies.h`) on a PC, without a board, and compares them with `tests/replies.txt`. The Rust tests of EasyFlash parse the same file.

## Provenance

The files of the table below were first byte-for-byte copies of the files of the same path in the `steamicc/codal-steami-samples` repository, commit `47c3b989165c197ddeaf60c334f721ac2b421a8b` (2024-10-30, the last commit of its `main` branch). That repository is going to be archived; this folder replaces it as the reference for the operator. `FUS_WS_Operator.cpp` has changed since (table decoding and `DELETE` answer), and `FUS_Replies.h` and `tests/` were written here.

| File here | Git blob of the original |
|-----------|----------|
| `samples/Peripherals/FUS_WS_Operator/FUS_WS_Operator.cpp` | `44186235d863b690ac934fd9d0d196909a789349` |
| `samples/Peripherals/FUS_WS_Operator/FUS_WS_Operator.h` | `1844b7b12d5aefe6555f6a675f0137ef7548bc28` |
| `samples/main.cpp` | `edb759159cd54701bd7b4c1d60244d8e72349cf6` |
| `CMakeLists.txt` | `333fa81fb5533abbf2884af7c820db152c830dfd` |
| `target.json` | `5bd4cbb0204349583614c39151023e4bc9ce17d9` |
| `target-locked.json` | `91d322f4bc013e97045bc8edf07c5cad0939c34b` |
| `LICENSE` | `a38b82ead6a694c21045c84be60ed9b346da4e1b` |

In that repository, the two operator files never changed after its first commit (`212ab1679e4d8393a501397c4dc591f579ebc739`, 2024-10-29). `samples/main.cpp`, `CMakeLists.txt`, `target.json` and `target-locked.json` make this folder a CODAL target, as it was in the original repository. Only the operator sample is kept: `samples/main.cpp` still lists the other samples, but with `FUS_WS_OPERATOR_SAMPLE` defined it only includes `FUS_WS_Operator.h`.

### The hex file and these sources

`wb55_operator.hex` is the build of this folder with the steps of [Rebuild](#rebuild). Two builds in separate folders gave the same file. SHA-256 sums:

```
7f704fd2697a2e26cadc323d08efd521e0c4017f6cf5cae8accaf995930a3a0d  wireless_stack/wb55_operator.hex
2e0ff88048f2ac7810beb691a86818882ef4d3ab386fd56479d05a624b07e21f  wireless_stack/wb55_operator_no_end.hex
```

Up to v1.4.2, EasyFlash had another build, added in commit `535758d` (2025-04-23), from a version of the sources that was never published: it also answered `Unknown command '%s'` to an unknown command. The present operator prints nothing in that case.

## License

- The files of this folder: MIT license, copyright (c) 2024 STeaMi Educational Foundation (see [`LICENSE`](LICENSE)). The repository they come from has the same license.
- These sources contain no file from STMicroelectronics. They include headers of the CODAL libraries, which are not copied here.
- The hex file also contains code compiled from those libraries:
  - [letssteam/codal-core](https://github.com/letssteam/codal-core): MIT license.
  - [letssteam/codal-stm32](https://github.com/letssteam/codal-stm32): BSD 3-Clause license. It includes STMicroelectronics code under its own licenses (`system/` and `inc/drivers/Bluetooth/STM32_WPAN_WB55/` in that repository). The FUS commands (`shci.h`, `shci.c`) come from `STM32_WPAN_WB55`, under the STMicroelectronics SLA0044 license (`inc/drivers/Bluetooth/STM32_WPAN_WB55/LICENSE.md`). SLA0044 requires this code to run only on or with an STMicroelectronics microcontroller (clause 4), which is the case for the STM32WB55, and does not require its notice in a binary embedded in such a microcontroller or used as a software update for it (clause 2). It also forbids putting that code under an open source license (clause 5): the MIT license above covers the files of this folder, not the hex file.
  - [letssteam/codal-stm32-STEAM32_WB55RG](https://github.com/letssteam/codal-stm32-STEAM32_WB55RG): MIT license, board support for the STeaMi.
  - newlib and libstdc++ from the Arm GNU toolchain.

## Rebuild

The build uses the CODAL build tool ([letssteam/codal](https://github.com/letssteam/codal)) and the Docker image `letssteam/makecode-toolchain:latest` (Arm GNU toolchain, CMake, Python), the same as the original continuous integration. The hex files of this repository were built on 2026-12-29 with commit `a22624a4d80825097e5543b44292ec2c6f5f5ce1` of the build tool and the image `sha256:957c27d3d589234f31a24e7ecb4dd5dc336055413b0161c751c3fbfeeef5f909`.

```sh
git clone https://github.com/letssteam/codal.git
cd codal
mkdir -p libraries
cp -r /path/to/DapLink-EasyFlash/fus-operator libraries/codal-steami-samples
cat > codal.json <<'EOF'
{
  "target": {
    "name": "codal-steami-samples",
    "url": "https://github.com/steamicc/DapLink-EasyFlash",
    "branch": "main",
    "type": "git"
  },
  "config": {
    "FUS_WS_OPERATOR_SAMPLE": 1
  }
}
EOF
docker run --rm -v "$PWD":/codal -w /codal letssteam/makecode-toolchain:latest ./build.py
```

- The target folder must be named `codal-steami-samples`, because `CMakeLists.txt` declares a library of that name. CODAL does not clone the target when `libraries/codal-steami-samples` already exists, so `url` is not used.
- Without `"dev": true`, CODAL reads `target-locked.json` and checks out the CODAL libraries at the commits it lists (codal-core `02c59a8`, codal-stm32 `bfdb5c8`, codal-stm32-STEAM32_WB55RG `d281ea2`). With `"dev": true` (as in the original continuous integration), it reads `target.json` and takes the `main` branches.
- The result is `STM32.hex` at the root of `codal/`. Copy it to `wireless_stack/wb55_operator.hex`, then build the variant without the end-of-file record:

```sh
head -n -1 wireless_stack/wb55_operator.hex > wireless_stack/wb55_operator_no_end.hex
```

The last line of `wb55_operator.hex` must be `:00000001FF`. `tests/run.sh` checks that the two files match. Then update the sums above.
