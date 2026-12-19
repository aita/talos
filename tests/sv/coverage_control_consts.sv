// predefined coverage control macros and $coverage_control results
// (IEEE 1800-2017 20.14.1)
module top;
  int r;
  initial begin
    $display("%0d %0d %0d %0d", `SV_COV_START, `SV_COV_STOP, `SV_COV_RESET, `SV_COV_CHECK);
    $display("%0d %0d", `SV_COV_MODULE, `SV_COV_HIER);
    $display("%0d %0d %0d %0d", `SV_COV_ASSERTION, `SV_COV_FSM_STATE, `SV_COV_STATEMENT, `SV_COV_TOGGLE);
    $display("%0d %0d %0d %0d %0d", `SV_COV_OVERFLOW, `SV_COV_ERROR, `SV_COV_NOCOV, `SV_COV_OK, `SV_COV_PARTIAL);
    // asking for toggle / statement coverage enables it (see code_coverage.sv)
    r = $coverage_control(`SV_COV_CHECK, `SV_COV_TOGGLE, `SV_COV_HIER, $root);
    $display("toggle check %0d", r);
    r = $coverage_control(`SV_COV_START, `SV_COV_STATEMENT, `SV_COV_MODULE, "top");
    $display("statement start %0d", r);
    // a bad control constant
    r = $coverage_control(7, `SV_COV_TOGGLE, `SV_COV_HIER, $root);
    $display("bad control %0d", r);
  end
endmodule
