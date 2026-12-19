# Sourced by run.sh and c/build.sh: sets XTASK to the xtask binary that
# provides the example's tools (cargo xtask mips asm|golden|mkhex), building
# it if XTASK is not set already (cargo xtask regress sets it).
if [ -z "$XTASK" ]; then
  _root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
  (cd "$_root" && cargo build -q --release -p xtask) || { echo "xtask build failed" >&2; return 1; }
  case "${CARGO_TARGET_DIR:-}" in
    /*) XTASK=$CARGO_TARGET_DIR/release/xtask ;;
    "") XTASK=$_root/target/release/xtask ;;
    *) XTASK=$_root/$CARGO_TARGET_DIR/release/xtask ;;
  esac
fi
export XTASK
