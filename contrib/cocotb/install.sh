#!/bin/sh
# Install Makefile.talos into cocotb's makefile directory so that SIM=talos
# works with the standard `include $(shell cocotb-config --makefiles)/Makefile.sim`.
set -e
here=$(cd "$(dirname "$0")" && pwd)
dst=$(cocotb-config --makefiles 2>/dev/null || python3 -m cocotb_tools.config --makefiles)/simulators
cp "$here/makefiles/simulators/Makefile.talos" "$dst/Makefile.talos"
echo "installed $dst/Makefile.talos"
