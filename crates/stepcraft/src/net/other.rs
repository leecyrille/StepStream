//! Systems without network folder support: what is mounted can be browsed.

use std::net::IpAddr;
use std::path::Path;

use stepcraft_config::netpath::Address;

use super::{Drive, Fail, Share, SignIn};

const MISSING: Fail =
    Fail::Missing("Connect the folder in your system first, then pick it under This computer");

pub fn is_network(_: &Path) -> bool {
    false
}

pub fn drives() -> Vec<Drive> {
    Vec::new()
}

pub fn connect(_: &Path, _: &Address, _: IpAddr) -> Result<(), Fail> {
    Err(MISSING)
}

pub fn shares(_: &Path, _: &str, _: IpAddr) -> Result<Vec<Share>, Fail> {
    Err(MISSING)
}

pub fn sign_in(_: &Path, _: &Address, _: IpAddr, _: Option<&SignIn>) -> Result<(), Fail> {
    Err(MISSING)
}
