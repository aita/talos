// UVM with its DPI-C code (--uvm-dpi, no UVM_NO_DPI): POSIX regular
// expressions and globs (uvm_re_match / uvm_glob_to_re) in uvm_config_db
// and uvm_resource_db lookups, and the command-line options that go through
// the DPI command-line reader: +UVM_TESTNAME, +uvm_set_config_int (with a
// glob), +uvm_set_config_string, +uvm_set_verbosity, uvm_cmdline_processor
// queries, and arguments read from a command file (-f dpi_config.f).
// uvm-tests: config_test
// uvm-dpi
// uvm-args: +uvm_set_config_int=uvm_test_top.env.b*,count,9 +uvm_set_config_string=uvm_test_top.env.a1,tag,from_cmdline -f tests/uvm/dpi_config.f
`include "uvm_macros.svh"
import uvm_pkg::*;

class agent extends uvm_component;
  int count = -1;
  int mode = -1;
  string tag = "none";
  // count is set by the automatic configuration of fields (from
  // uvm_config_db#(int) or +uvm_set_config_int), mode and tag by gets
  `uvm_component_utils_begin(agent)
    `uvm_field_int(count, UVM_DEFAULT)
  `uvm_component_utils_end
  function new(string name, uvm_component parent); super.new(name, parent); endfunction
  function void build_phase(uvm_phase phase);
    super.build_phase(phase);
    void'(uvm_config_db#(int)::get(this, "", "mode", mode));
    void'(uvm_config_db#(string)::get(this, "", "tag", tag));
  endfunction
  task run_phase(uvm_phase phase);
    `uvm_info("CFG", $sformatf("count=%0d mode=%0d tag=%s", count, mode, tag), UVM_LOW)
    `uvm_info("VERB", "a UVM_HIGH message", UVM_HIGH)
  endtask
endclass

class env extends uvm_env;
  `uvm_component_utils(env)
  agent a0, a1, a10, b0;
  function new(string name, uvm_component parent); super.new(name, parent); endfunction
  function void build_phase(uvm_phase phase);
    a0 = agent::type_id::create("a0", this);
    a1 = agent::type_id::create("a1", this);
    a10 = agent::type_id::create("a10", this);
    b0 = agent::type_id::create("b0", this);
  endfunction
endclass

class config_test extends uvm_test;
  `uvm_component_utils(config_test)
  env e;
  function new(string name, uvm_component parent); super.new(name, parent); endfunction
  function void build_phase(uvm_phase phase);
    int x;
    // globs: '*' any string, '?' one character
    uvm_config_db#(int)::set(this, "env.a*", "count", 5);
    uvm_config_db#(int)::set(this, "env.a?", "mode", 1);
    // a regular expression (POSIX ERE between slashes)
    uvm_config_db#(int)::set(null, "/^uvm_test_top\\.env\\.(a10|b0)$/", "mode", 7);
    // resources in other scopes
    uvm_resource_db#(int)::set("/^cfg[0-9]+$/", "limit", 42);
    uvm_resource_db#(int)::set("cfg.*", "limit", 43);
    e = env::type_id::create("env", this);
    if (uvm_resource_db#(int)::read_by_name("cfg12", "limit", x))
      `uvm_info("RES", $sformatf("cfg12 limit=%0d", x), UVM_LOW)
    if (uvm_resource_db#(int)::read_by_name("cfg.x", "limit", x))
      `uvm_info("RES", $sformatf("cfg.x limit=%0d", x), UVM_LOW)
    if (!uvm_resource_db#(int)::read_by_name("cfgx", "limit", x))
      `uvm_info("RES", "cfgx has no limit", UVM_LOW)
  endfunction
  task run_phase(uvm_phase phase);
    uvm_cmdline_processor clp = uvm_cmdline_processor::get_inst();
    string vals[$];
    phase.raise_objection(this);
    `uvm_info("RE", $sformatf("uvm_re_match: %0d %0d %0d %0d",
      uvm_re_match("/^[a-c]+[0-9]{2}$/", "abc12"), uvm_re_match("/^[a-c]+[0-9]{2}$/", "abd12"),
      uvm_re_match(uvm_glob_to_re("top.*.x?"), "top.u.v.xy"), uvm_re_match(uvm_glob_to_re("top.*.x?"), "top.xy")), UVM_LOW)
    `uvm_info("RE", $sformatf("uvm_glob_to_re: %s %s", uvm_glob_to_re("a.b*c?"), uvm_glob_to_re("/^x+$/")), UVM_LOW)
    `uvm_info("CLP", $sformatf("+MY_ARG= matches: %0d", clp.get_arg_values("+MY_ARG=", vals)), UVM_LOW)
    foreach (vals[i]) `uvm_info("CLP", $sformatf("  %s", vals[i]), UVM_LOW)
    `uvm_info("CLP", $sformatf("+UVM_TESTNAME= matches: %0d", clp.get_arg_matches("/^\\+UVM_TESTNAME=/", vals)), UVM_LOW)
    #10;
    phase.drop_objection(this);
  endtask
endclass

module top;
  initial run_test();
endmodule
