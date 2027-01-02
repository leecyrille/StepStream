//! Windows resources: the icon, the name and a manifest that asks for
//! administrator rights, which writing to a whole card needs. Without `windres`
//! the build still succeeds, with a warning.

use std::path::PathBuf;
use std::process::Command;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="requireAdministrator" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
</assembly>
"#;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=WINDRES");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico = here.join("../../brand/out/icons/StepStream.ico");
    println!("cargo::rerun-if-changed={}", ico.display());
    let slashes = |p: &PathBuf| p.to_string_lossy().replace('\\', "/");
    let manifest = out.join("card.manifest");
    std::fs::write(&manifest, MANIFEST).expect("writing the manifest");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let strings = [
        ("CompanyName", "The StepStream authors"),
        ("FileDescription", "StepStream Card Maker"),
        ("FileVersion", version.as_str()),
        ("ProductName", "StepStream Card Maker"),
        ("ProductVersion", version.as_str()),
    ]
    .map(|(k, v)| format!("      VALUE \"{k}\", \"{v}\"\n"))
    .concat();
    let script = format!(
        "1 ICON \"{}\"\n1 24 \"{}\"\n1 VERSIONINFO\nFILEOS 0x40004\nFILETYPE 0x1\nBEGIN\n  \
         BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904B0\"\n    BEGIN\n{strings}    END\n  END\n  \
         BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n  END\nEND\n",
        slashes(&ico),
        slashes(&manifest),
    );
    let (rc, obj) = (out.join("card.rc"), out.join("card-res.o"));
    std::fs::write(&rc, script).expect("writing card.rc");
    let windres = std::env::var("WINDRES").unwrap_or("x86_64-w64-mingw32-windres".into());
    let made = Command::new(&windres)
        .args(["--input-format=rc", "--output-format=coff", "-i"])
        .arg(&rc)
        .arg("-o")
        .arg(&obj)
        .status();
    if made.is_ok_and(|s| s.success()) {
        println!("cargo::rustc-link-arg-bins={}", obj.display());
    } else {
        println!("cargo::warning={windres} failed: no icon, and Windows won't ask for administrator rights");
    }
}
