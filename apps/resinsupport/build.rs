//! Embeds the icon and the version resource in the Windows executable, so Explorer, the taskbar
//! and the file's Details tab show ResinSupport. Adapted from SolidCraft's `apps/solidcraft/build.rs`
//! (MIT OR Apache-2.0) at `cd1d2449b`; see ATTRIBUTION.md.
#![forbid(unsafe_code)]

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/app/windows/resinsupport.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RESINSUPPORT_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);
    let copy = out.join("resinsupport.ico");
    std::fs::copy(icon, &copy)?;
    let rc = out.join("resinsupport.rc");
    // A release build's version may carry a suffix the crate's does not (RESINSUPPORT_VERSION,
    // packaging/windows/package.ps1).
    let version = std::env::var("RESINSUPPORT_VERSION").or_else(|_| std::env::var("CARGO_PKG_VERSION"))?;
    let icon_line = format!("1 ICON \"{}\"\n", copy.display().to_string().replace('\\', "/"));
    std::fs::write(&rc, format!("{icon_line}{}", version_resource(&version)))?;
    match embed_resource::compile_for(&rc, ["resinsupport"], embed_resource::NONE) {
        // A cross-build from Linux or macOS without llvm-rc (a `cargo check`, `cargo xwin`) still
        // builds, without the icon; on Windows a missing rc.exe fails, so a release never lacks it.
        embed_resource::CompilationResult::NotAttempted(why) if !cfg!(windows) => {
            println!("cargo:warning=no icon or version resource in the .exe: {why}");
            Ok(())
        }
        result => Ok(result.manifest_required()?),
    }
}

/// `FileVersion` and `ProductVersion` strings are the package version verbatim (`0.2.0-rc.1`); the
/// binary `FILEVERSION` fields need four numbers and take the leading `major.minor.patch`.
fn version_resource(version: &str) -> String {
    let mut numbers = version.split(['-', '+']).next().unwrap_or("").split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    let mut next = || numbers.next().unwrap_or(0);
    let (major, minor, patch) = (next(), next(), next());
    format!(
        "1 VERSIONINFO\nFILEVERSION {major},{minor},{patch},0\nPRODUCTVERSION {major},{minor},{patch},0\nFILEOS 0x40004\nFILETYPE 0x1\n{{\nBLOCK \"StringFileInfo\"\n{{\nBLOCK \"040904B0\"\n{{\nVALUE \"CompanyName\", \"ResinSupport contributors\"\nVALUE \"FileDescription\", \"ResinSupport\"\nVALUE \"FileVersion\", \"{version}\"\nVALUE \"InternalName\", \"resinsupport\"\nVALUE \"OriginalFilename\", \"resinsupport.exe\"\nVALUE \"ProductName\", \"ResinSupport\"\nVALUE \"ProductVersion\", \"{version}\"\n}}\n}}\nBLOCK \"VarFileInfo\"\n{{\nVALUE \"Translation\", 0x0409, 1200\n}}\n}}\n"
    )
}
