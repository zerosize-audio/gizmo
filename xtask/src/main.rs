//! `cargo xtask bundle` builds the plugins; `cargo xtask cad` writes the
//! model of the hardware.

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod au;
mod cad;

fn main() -> nih_plug_xtask::Result<()> {
    let command = std::env::args().nth(1).unwrap_or_default();
    if command == "cad" {
        return Ok(cad::write()?);
    }
    nih_plug_xtask::main()?;
    #[cfg(target_os = "macos")]
    if command.starts_with("bundle") {
        au::write()?;
    }
    Ok(())
}
