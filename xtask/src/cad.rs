//! Evaluates `cad/gizmo.sculta` with Sculta and writes the model that the
//! plugin draws and a blueprint. Strict: a part that is not watertight fails
//! the run and nothing is written.

use std::{io, path::Path, process::Command};

pub fn write() -> io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let status = Command::new("sculta")
        .current_dir(root)
        .args(["eval", "--strict", "--scene"])
        .args(["--out", "crates/gizmo-plugin/assets/gizmo_cad.glb"])
        .args(["--draw", "cad/gizmo_blueprint.svg"])
        .arg("cad/gizmo.sculta")
        .status()
        .map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("cannot run sculta ({e}); install it from https://github.com/wrong-nebula/sculta"),
            )
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("sculta: {status}")))
    }
}
