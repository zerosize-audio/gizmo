//! `cargo xtask bundle` builds the plugins; `cargo xtask cad` writes the
//! model of the hardware.

mod cad;

fn main() -> nih_plug_xtask::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("cad") {
        return Ok(cad::write()?);
    }
    nih_plug_xtask::main()
}
