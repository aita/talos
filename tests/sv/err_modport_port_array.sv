// rejected: writing an input member of the modport through an element of
// an interface port array (25.5)
interface bus_if;
  logic value;
  modport consumer(input value);
endinterface
module bad(bus_if.consumer bus [2]);
  assign bus[1].value = 1'b1;
endmodule
module top;
  bus_if b [2] ();
  bad u(.bus(b));
endmodule
