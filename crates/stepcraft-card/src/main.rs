//! StepStream Card Maker: one file, one button. Writes the Raspberry Pi 4 card
//! image that is packed into this program onto an SD card, with the person's
//! Wi-Fi in it. See docs/PI-IMAGE.md.
//!
//! Without a window, for tests:
//! `--package FILE` (another file with an image), `--set name=value`, then
//! `--to-file FILE` or, on Windows, `--to-disk N` (any disk, be careful); `--log FILE`.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod disks;
mod package;
mod settings;
mod window;
mod write;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result};

use package::Package;

#[derive(Default)]
struct Args {
    package: Option<PathBuf>,
    set: Vec<(String, String)>,
    to_file: Option<PathBuf>,
    to_disk: Option<u32>,
    log: Option<PathBuf>,
}

fn args() -> Result<Args> {
    let mut args = Args::default();
    let mut rest = std::env::args().skip(1);
    while let Some(arg) = rest.next() {
        let value = rest
            .next()
            .with_context(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--package" => args.package = Some(value.into()),
            "--to-file" => args.to_file = Some(value.into()),
            "--to-disk" => args.to_disk = Some(value.parse()?),
            "--log" => args.log = Some(value.into()),
            "--set" => {
                let (key, value) = value.split_once('=').context("--set name=value")?;
                args.set.push((key.into(), value.into()));
            }
            _ => anyhow::bail!("unknown: {arg}"),
        }
    }
    Ok(args)
}

fn without_a_window(args: &Args, package: &Package) -> Result<()> {
    let set: Vec<(&str, &str)> = args
        .set
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let text = settings::fill_in(&package.settings()?, &set)?;
    let stop = AtomicBool::new(false);
    if let Some(path) = &args.to_file {
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        write::write_card(package, &text, &mut file, &stop, |_, _| {})?;
    }
    #[cfg(windows)]
    if let Some(number) = args.to_disk {
        let size = disks::Card::size(number).context("no such disk")?;
        let mut card = disks::Card::open(number, size)?;
        write::write_card(package, &text, &mut card, &stop, |_, _| {})?;
        card.show();
    }
    Ok(())
}

fn main() {
    let args = match args() {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e:#}");
            std::process::exit(2);
        }
    };
    let path = args
        .package
        .clone()
        .or_else(|| std::env::current_exe().ok());
    let package = path
        .context("where is this program?")
        .and_then(|p| Package::open(&p));
    if args.to_file.is_none() && args.to_disk.is_none() {
        window::open(package);
        return;
    }
    let done = package.and_then(|p| without_a_window(&args, &p));
    let text = match &done {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("{e:#}"),
    };
    println!("{text}");
    if let Some(log) = &args.log {
        let _ = std::fs::write(log, &text);
    }
    std::process::exit(i32::from(done.is_err()));
}
