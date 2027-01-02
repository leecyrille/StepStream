//! macOS: links Apple's compiler runtime. SDL asks which macOS it runs on through it
//! (`__isPlatformVersionAtLeast`), and Rust leaves out what Apple's own compiler adds by itself.

use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = Command::new("xcrun")
        .args(["clang", "--print-resource-dir"])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let dir = String::from_utf8_lossy(&o.stdout);
            println!("cargo::rustc-link-search={}/lib/darwin", dir.trim());
            println!("cargo::rustc-link-lib=clang_rt.osx");
        }
        _ => println!("cargo::warning=no Xcode command line tools: SDL may not link"),
    }
}
