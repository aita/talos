// strings longer than 2048 characters passed to and from C: input
// arguments (const char*), results, output and inout arguments, and the
// arguments and result of an exported function called from C
module top;
  import "DPI-C" function int c_strlen(input string s);
  import "DPI-C" function int c_count(input string s, input byte c);
  import "DPI-C" function string c_make(input int n, input byte c);
  import "DPI-C" function void c_twice(input string s, output string o, inout string io);
  import "DPI-C" context function int c_call_sv(input int n);

  export "DPI-C" function sv_long;

  function string sv_long(input string s, input int n);
    string r = "";
    for (int i = 0; i < n; i++) r = {r, s};
    return r;
  endfunction

  string s, o, io;
  initial begin
    s = "";
    for (int i = 0; i < 1000; i++) s = {s, "abc"};
    $display("strlen %0d count %0d", c_strlen(s), c_count(s, "b"));
    o = c_make(100000, "q");
    $display("make %0d %s", o.len(), o.substr(99997, 99999));
    io = {s, "-tail"};
    c_twice(s, o, io);
    $display("twice %0d %s / %0d %s", o.len(), o.substr(5995, 5999), io.len(), io.substr(io.len() - 6, io.len() - 1));
    $display("export %0d", c_call_sv(4000));
    $finish;
  end
endmodule
