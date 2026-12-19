// events named through a package or a class scope (pkg::e, C::e), and
// triggered from a fork ... join_none in a function through a virtual
// interface
interface ifc;
  event ev;
endinterface
package pk;
  event pe;
endpackage
class C;
  static event sev;
  virtual ifc vif;
  function void kick();
    fork
      begin #5; ->> vif.ev; end
    join_none
  endfunction
endclass
module top;
  ifc i0();
  initial begin
    C c = new;
    c.vif = i0;
    c.kick();
    fork
      begin @(i0.ev); $display("%0t vif ev", $time); end
      begin @(pk::pe); $display("%0t pe", $time); end
      begin wait(pk::pe.triggered); $display("%0t pe triggered", $time); end
      begin @(C::sev); $display("%0t sev", $time); end
    join_none
    #10 -> pk::pe;
    #10 -> C::sev;
  end
endmodule
