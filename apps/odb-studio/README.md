# OpenDarwinBoot Studio (`odb-studio`)

Cross-platform desktop studio (Tauri 2.0 + React/TypeScript + Rust) uniting:
1. **Hardware Scan & Solver (`odb-probe` + `odb-solver`)**
2. **OpenCore EFI, ACPI SSDT & Driver Synthesizer (`odb-synth`)**
3. **Zero-Mac Apple Recovery Fetcher & Rufus-Style Boot Disk Imager (`odb-fetch` + `odb-flash`)**
4. **Mach-O & KernelCollection Inspector (`odb-kc`)**

## Development (Windows / Linux / macOS)

```bash
cd apps/odb-studio
npm install
npm run build
cargo tauri dev
```
