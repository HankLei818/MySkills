# Third-party notices

MySkills is distributed under the [MIT License](LICENSE). The libraries, fonts and other components it uses retain their own terms.

**[Download the license texts and credits for MySkills 1.3.0](https://github.com/HankLei818/MySkills/releases/download/v1.3.0/THIRD-PARTY-NOTICES.txt)**. Keep this file with the executable when redistributing it. The [release](https://github.com/HankLei818/MySkills/releases/tag/v1.3.0) also provides checksums.

## What the file covers

The alphabetical index maps each package and version to its targets, declared license and numbered notices. It covers the macOS Apple Silicon, Windows x64 and Linux x64 dependency trees from [Cargo.lock](Cargo.lock), including build tools and procedural macros. The Windows GNU cross-build is listed separately from MSVC. Some entries are only used during compilation.

- **Embedded fonts** include Hack Regular, Noto Emoji, Ubuntu Light and the emoji icon font supplied by `epaint_default_fonts`. The file records their individual credits and licenses. Additional system fonts are read from the user's computer.
- **Native libraries** include the SQLite amalgamation and Zstandard. The index separates their notices from the terms for the Rust bindings.
- **Other credits** include the Independent JPEG Group, W3C keyboard and cursor definitions, Khronos registries and Wayland protocol inputs. This software is based in part on the work of the Independent JPEG Group.

Section 3 records version-specific upstream sources and identifies packages that declare a license without shipping its full text. The inventory excludes unrelated lockfile entries, operating system libraries and separately installed agents. The [Rust project license page](https://rust-lang.org/policies/licenses/) describes the toolchain licenses. For the standard library, see `share/doc/rust/COPYRIGHT-library.html` in the corresponding toolchain with documentation installed.

## Check the inventory

From the source directory, list a target's regular and build dependencies with Cargo.

```sh
cargo tree --locked --target aarch64-apple-darwin --edges normal,build
cargo tree --locked --target x86_64-pc-windows-msvc --edges normal,build
cargo tree --locked --target x86_64-unknown-linux-gnu --edges normal,build
cargo tree --locked --target x86_64-pc-windows-gnu --edges normal,build
```

For a different version or feature selection, check the matching source packages and any bundled materials before reusing the notices.
