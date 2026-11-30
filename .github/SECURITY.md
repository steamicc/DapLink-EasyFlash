# Security Policy

## Supported Versions

| Version | Supported |
|---------|-----------|
| latest release | Yes |
| older releases | No |

Only the most recent release receives security updates. Releases are published
from `main` by semantic-release (tags `vX.Y.Z`, see the
[releases page](https://github.com/steamicc/DapLink-EasyFlash/releases)). A fix
ships in a new release: download the new archive to get it.

## Reporting a Vulnerability

If you discover a security vulnerability in this project, please report it responsibly.

**Do not open a public issue.**

Instead, use one of the following methods:

1. **GitHub Security Advisories** (preferred): use the [Report a vulnerability](https://github.com/steamicc/DapLink-EasyFlash/security/advisories/new) button on the Security tab of this repository.
2. **Email**: contact the maintainers at [sebastien.nedjar@univ-amu.fr](mailto:sebastien.nedjar@univ-amu.fr).

Please include:

* A description of the vulnerability
* Steps to reproduce or a proof of concept
* The affected version(s)
* Any potential impact

## Response

We will acknowledge your report within **7 days** and aim to provide a fix or mitigation within **30 days**, depending on severity.

## Scope

This policy covers the EasyFlash application (`src/`), its release archives, the
OpenOCD scripts in `configs/`, the FUS operator built from `fus-operator/` and
the build/CI tooling. It does **not** cover:

* OpenOCD (report upstream at [openocd.org](https://openocd.org))
* The DAPLink bootloader and firmware (maintained in [steamicc/DAPLink](https://github.com/steamicc/DAPLink)): send a vulnerability in them to the email contact above, not to a public issue
* The STM32WB wireless stacks and the FUS in `wireless_stack/` (STMicroelectronics binaries, report upstream to STMicroelectronics)
* The STeaMi board hardware
* Third-party dependencies (Rust crates, npm packages — report upstream to the respective package maintainers)

## Automated Security

This repository has the following GitHub security features enabled:

* **Dependabot alerts** for dependency vulnerability detection
* **Dependabot security updates** for automatic fix pull requests
