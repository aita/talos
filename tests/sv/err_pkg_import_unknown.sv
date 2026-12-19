// rejected: a package importing an unknown package; the error names the
// line of the import (it used to name line 0 of the first source file)
package a;
  int x;
endpackage
package b;
  import a::*;
  import missing_pkg::*;
  int y;
endpackage
module t;
  initial $display(b::y);
endmodule
