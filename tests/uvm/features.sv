// UVM object and component features: field macros with print/sprint/
// compare/clone/copy, randomize with inline constraints, uvm_tlm_fifo,
// uvm_event, report catcher demotion, config_db, report server counts.
// uvm-tests: feat_test
`include "uvm_macros.svh"
import uvm_pkg::*;

typedef enum bit [1:0] { READ, WRITE, IDLE } kind_e;

class pkt extends uvm_sequence_item;
  rand bit [7:0] addr;
  rand bit [15:0] data;
  rand kind_e kind;
  bit [3:0] tags[$];
  string note;
  constraint c_addr { addr inside {[8'h10:8'h1f]}; }
  `uvm_object_utils_begin(pkt)
    `uvm_field_int(addr, UVM_ALL_ON | UVM_HEX)
    `uvm_field_int(data, UVM_ALL_ON)
    `uvm_field_enum(kind_e, kind, UVM_ALL_ON)
    `uvm_field_queue_int(tags, UVM_ALL_ON)
    `uvm_field_string(note, UVM_ALL_ON)
  `uvm_object_utils_end
  function new(string name = "pkt"); super.new(name); endfunction
endclass

class catcher extends uvm_report_catcher;
  int seen;
  function new(string name = "catcher"); super.new(name); endfunction
  function action_e catch();
    if (get_id() == "DEMOTE") begin
      seen++;
      set_severity(UVM_INFO);
      set_message({get_message(), " (demoted)"});
    end
    return THROW;
  endfunction
endclass

class feat_test extends uvm_test;
  `uvm_component_utils(feat_test)
  uvm_tlm_fifo #(pkt) fifo;
  uvm_event ev;
  function new(string name, uvm_component parent); super.new(name, parent); endfunction
  function void build_phase(uvm_phase phase);
    int depth;
    fifo = new("fifo", this, 4);
    ev = new("ev");
    uvm_config_db#(int)::set(this, "*", "depth", 3);
    if (uvm_config_db#(int)::get(this, "child", "depth", depth))
      `uvm_info("CFG", $sformatf("depth=%0d", depth), UVM_LOW)
  endfunction
  task run_phase(uvm_phase phase);
    pkt p, q, r;
    catcher c = new;
    phase.raise_objection(this);
    uvm_report_cb::add(null, c);
    p = pkt::type_id::create("p");
    p.addr = 8'h12; p.data = 16'd513; p.kind = WRITE; p.tags = '{1, 2, 3}; p.note = "first";
    p.print();
    `uvm_info("SPRINT", p.sprint(uvm_default_line_printer), UVM_LOW)
    $cast(q, p.clone());
    `uvm_info("CMP", $sformatf("clone compare=%0d", p.compare(q)), UVM_LOW)
    q.data = 7;
    `uvm_info("CMP", $sformatf("after change compare=%0d", p.compare(q)), UVM_LOW)
    r = new("r");
    r.copy(p);
    `uvm_info("COPY", $sformatf("addr=%0h data=%0h kind=%s tags=%0d note=%s", r.addr, r.data, r.kind.name(), r.tags.size(), r.note), UVM_LOW)
    void'(std::randomize());
    if (!p.randomize() with { kind == READ; }) `uvm_error("RAND", "randomize failed")
    `uvm_info("RAND", $sformatf("addr in range=%0d kind=%s", p.addr inside {[8'h10:8'h1f]}, p.kind.name()), UVM_LOW)
    fork
      begin
        pkt x;
        for (int i = 0; i < 6; i++) begin
          x = pkt::type_id::create($sformatf("x%0d", i));
          x.data = i;
          fifo.put(x);
        end
        `uvm_info("FIFO", $sformatf("producer done at %0t", $time), UVM_LOW)
      end
      begin
        pkt y;
        repeat (6) begin
          #5 fifo.get(y);
          `uvm_info("FIFO", $sformatf("got %s data=%0d used=%0d", y.get_name(), y.data, fifo.used()), UVM_LOW)
        end
        ev.trigger();
      end
      begin
        ev.wait_trigger();
        `uvm_info("EV", $sformatf("event at %0t", $time), UVM_LOW)
      end
    join
    `uvm_warning("DEMOTE", "this warning is demoted")
    `uvm_info("CATCH", $sformatf("caught %0d", c.seen), UVM_LOW)
    phase.drop_objection(this);
  endtask
  function void report_phase(uvm_phase phase);
    uvm_report_server svr = uvm_report_server::get_server();
    `uvm_info("REPORT", $sformatf("warnings=%0d", svr.get_severity_count(UVM_WARNING)), UVM_LOW)
  endfunction
endclass

module top;
  initial run_test();
endmodule
