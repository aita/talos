// command file: library directory, extensions, include dirs and defines
-y tests/e2/lib
+libext+.v
+incdir+tests/e2/inc
+define+WIDTH=8
+define+MODE=3
-v tests/e2/lib/cells.vlib
