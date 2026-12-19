// rejected: an interface port without a modport connected to a port with
// one keeps the modport's restriction: `hidden` is not visible (25.5)
interface bus_if;
  logic value, hidden;
  modport consumer(input value);
endinterface
module child(bus_if bus);
  logic s;
  assign s = bus.hidden;
endmodule
module parent(bus_if.consumer bus);
  child u(.bus(bus));
endmodule
module top;
  bus_if b();
  parent p(.bus(b));
endmodule
