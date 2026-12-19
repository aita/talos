// The smallest UVM test: a test component whose run phase raises an
// objection, reports a message, waits and drops the objection.
// uvm-tests: hello_test
`include "uvm_macros.svh"
import uvm_pkg::*;

class hello_test extends uvm_test;
  `uvm_component_utils(hello_test)
  function new(string name, uvm_component parent);
    super.new(name, parent);
  endfunction
  task run_phase(uvm_phase phase);
    phase.raise_objection(this);
    `uvm_info("HELLO", "hello from the run phase", UVM_LOW)
    #10;
    `uvm_info("HELLO", $sformatf("done at %0t", $time), UVM_LOW)
    phase.drop_objection(this);
  endtask
endclass

module top;
  initial run_test();
endmodule
