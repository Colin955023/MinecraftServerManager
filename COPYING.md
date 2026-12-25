Minecraft Server Manager
Copyright (C) 2025-2027 Minecraft Server Manager Team
Copyright (C) 2025-2027 Colin955023

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU General Public License as published by
the Free Software Foundation, version 3.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
GNU General Public License for more details.

You should have received a copy of the GNU General Public License
along with this program.  If not, see <https://www.gnu.org/licenses/>.

This program incorporates work covered by the following copyright and
permission notices. Because it includes GPL-3.0-only code, the program as a
whole is conveyed under GPL-3.0-only.

---

## Prism Launcher (`crates/msm-domain/src/flex_version.rs`)

`flex_version.rs` is a Rust translation and modification of `launcher/Version.h`
and `launcher/Version.cpp` from Prism Launcher
(<https://github.com/PrismLauncher/PrismLauncher>, GPL-3.0-only).
Changes: translated from C++ to Rust; module version-string normalization
added.

    Prism Launcher - Minecraft Launcher
    Copyright (C) 2023 flowln <flowlnlnln@gmail.com>
    Copyright (C) 2022 Sefa Eyeoglu <contact@scrumplex.net>
    Copyright (c) 2026 Trial97 <alexandru.tripon97@gmail.com>

    This program is free software: you can redistribute it and/or modify
    it under the terms of the GNU General Public License as published by
    the Free Software Foundation, version 3.

    This program is distributed in the hope that it will be useful,
    but WITHOUT ANY WARRANTY; without even the implied warranty of
    MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
    GNU General Public License for more details.

    You should have received a copy of the GNU General Public License
    along with this program.  If not, see <https://www.gnu.org/licenses/>.

The update-check and compatibility flow (resolving only missing required
dependencies, treating installed and Jar-in-Jar embedded dependencies as
satisfied, expanding Quilt queries to include Fabric, filtering client-only
projects, and warning on major-version jumps) follows the behavior of Prism
Launcher's mod management dialogs. No code was copied for it; it is credited
here as a courtesy.

---

## Bundled third-party components

The single-file executable statically links Rust dependencies (including Slint,
Tokio, Reqwest/Rustls, Serde, Zip, and Windows API bindings). Key top-level
components include:

| Component | License |
| --- | --- |
| Slint (`slint`) | GPL-3.0-only / Royalty-free / Commercial (<https://github.com/slint-ui/slint>) |
| Tokio (`tokio`) | MIT (<https://github.com/tokio-rs/tokio>) |
| Reqwest / Rustls | MIT / Apache-2.0 (<https://github.com/seanmonstar/reqwest>, <https://github.com/rustls/rustls>) |
| Serde / `serde_json` | MIT / Apache-2.0 (<https://github.com/serde-rs/serde>) |
| `zip` | MIT (<https://github.com/zip-rs/zip2>) |
| `windows` / `windows-sys` | MIT / Apache-2.0 (<https://github.com/microsoft/windows-rs>) |
