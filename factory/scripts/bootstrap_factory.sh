#!/usr/bin/env bash
set -euo pipefail

# Bootstrap a new Synth Emulator Software Factory project, quarantine incoming firmware
# outside Git (private-os/), copy factory/ + .claude/ + .agents/, and write .synth-factory/state.json.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
KIT_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

TARGET=""
SYNTH_NAME=""
SLUG=""
FIRMWARE=""
PHOTOS=""
THEME="silver"
MIN_RT="10.0"

usage() {
  cat <<'EOF'
Usage:
  bootstrap_factory.sh --target <dir> --name "<Synth Name>" --slug <crate_slug> --firmware <file> [--photos <path-or-url>] [--theme silver|studio|blueprint|custom]
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --target)   TARGET="${2:-}"; shift 2 ;;
    --name)     SYNTH_NAME="${2:-}"; shift 2 ;;
    --slug)     SLUG="${2:-}"; shift 2 ;;
    --firmware) FIRMWARE="${2:-}"; shift 2 ;;
    --photos)   PHOTOS="${2:-}"; shift 2 ;;
    --theme)    THEME="${2:-}"; shift 2 ;;
    --min-rt)   MIN_RT="${2:-}"; shift 2 ;;
    -h|--help)  usage; exit 0 ;;
    *)          echo "Unknown arg: $1" >&2; usage; exit 1 ;;
  esac
done

if [[ -z "$TARGET" || -z "$SYNTH_NAME" || -z "$SLUG" || -z "$FIRMWARE" ]]; then
  echo "Error: --target, --name, --slug, and --firmware are required." >&2
  usage
  exit 1
fi
if [[ ! -e "$FIRMWARE" ]]; then
  echo "Error: firmware path does not exist: $FIRMWARE" >&2
  exit 1
fi

mkdir -p "$TARGET"
TARGET="$(cd "$TARGET" && pwd)"

if [[ ! -d "$TARGET/.git" ]]; then
  git -C "$TARGET" init -b main
fi

# Strict BYO OS/ROM .gitignore
cat > "$TARGET/.gitignore" <<'EOF'
/target
/private-os
/screenshots
/renders
*.sys
*.SYS
*.rom
*.ROM
*.eprom
*.EPROM
*.bin
*.BIN
*.syx
*.SYX
*.hex
*.HEX
*.s19
*.mid
*.MID
*.pdf
*.PDF
*.wav
*.WAV
.DS_Store
EOF

# Install dual-platform factory kit into the target repo
"$KIT_ROOT/install.sh" --workspace "$TARGET"

# Quarantine incoming firmware/archive outside Git
mkdir -p "$TARGET/private-os" "$TARGET/.synth-factory" "$TARGET/docs" "$TARGET/cad"
FW_BASE="$(basename "$FIRMWARE")"
cp -R "$FIRMWARE" "$TARGET/private-os/$FW_BASE"
if [[ "$FW_BASE" == *.zip || "$FW_BASE" == *.ZIP ]]; then
  mkdir -p "$TARGET/private-os/extracted"
  unzip -o -q "$TARGET/private-os/$FW_BASE" -d "$TARGET/private-os/extracted"
fi

# Compute forensic fingerprints (never store raw firmware bytes in state.json)
python3 - "$TARGET" "$SYNTH_NAME" "$SLUG" "$THEME" "$MIN_RT" "$PHOTOS" <<'PY'
import hashlib, json, os, sys
from datetime import datetime, timezone

target, name, slug, theme, min_rt, photos = sys.argv[1:7]
priv = os.path.join(target, "private-os")
files = []
for root, _, fns in os.walk(priv):
    for fn in sorted(fns):
        p = os.path.join(root, fn)
        rel = os.path.relpath(p, priv)
        h = hashlib.sha256()
        with open(p, "rb") as f:
            for chunk in iter(lambda: f.read(65536), b""):
                h.update(chunk)
        files.append({"filename": rel, "size_bytes": os.path.getsize(p), "sha256": h.hexdigest()})

now = datetime.now(timezone.utc).isoformat()
state = {
    "synth_name": name,
    "plugin_slug": slug,
    "theme": theme,
    "min_realtime_x": float(min_rt),
    "inputs": {
        "firmware_quarantine_dir": "private-os",
        "firmware_files": files,
        "device_photos": [p.strip() for p in photos.split(",") if p.strip()],
    },
    "hardware": {
        "cpu_isa": "",
        "audio_asics": [],
        "native_sample_rate_hz": 44100,
        "has_pcm_rom": False,
        "needs_cc0_rom": False,
        "synth_tabs": [],
    },
    "metrics": {
        "boot_ms": None,
        "realtime_x": None,
        "sculta_watertight": False,
        "test_count": 0,
        "clean_repo_ok": True,
    },
    "phases": {
        "0": {"status": "done", "notes": "Bootstrapped workspace and quarantined firmware into private-os/", "updated_at": now},
        "1": {"status": "pending"},
        "2": {"status": "pending"},
        "3": {"status": "pending"},
        "4": {"status": "pending"},
        "5": {"status": "pending"},
        "6": {"status": "pending"},
        "7": {"status": "pending"},
    },
}
out = os.path.join(target, ".synth-factory", "state.json")
with open(out, "w") as f:
    json.dump(state, f, indent=2)
    f.write("\n")
print(f"Wrote {out} ({len(files)} quarantined file(s))")
PY

"$TARGET/factory/scripts/audit_clean_repo.sh" "$TARGET"
echo ""
echo "Workspace ready at: $TARGET"
echo "  Claude Code:  cd \"$TARGET\" && claude   ->  /synth-factory"
echo "  Antigravity:  open \"$TARGET\"          ->  run_workflow .agents/workflows/synth-factory/workflow.py"
