// Upward name referencing by module (definition) name, IEEE 1800-2017 23.8:
// `core.id` from deep below an instance of module `core` whose instance
// name differs.
module leaf;
  initial #1 $display("%m sees id=%0d tag=%0d", core.id, core.u_mid.tag);
endmodule
module mid;
  int tag = 5;
  leaf u_leaf ();
endmodule
module core #(parameter int ID = 0) ();
  int id = ID;
  mid u_mid ();
endmodule
module t;
  core #(.ID(3)) u_core_a ();
  core #(.ID(9)) u_core_b ();
endmodule
