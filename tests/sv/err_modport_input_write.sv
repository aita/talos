// rejected: an input of a modport is not written through the port
// (IEEE 1800-2017 25.5)
interface bus_if;
  logic value;
  modport consumer(input value);
endinterface
module user(bus_if.consumer bus);
  assign bus.value = 1'b1;
endmodule
module top;
  bus_if bus();
  user u(.bus(bus));
endmodule
