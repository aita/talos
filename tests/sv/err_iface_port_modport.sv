// rejected: the modport of an interface port is declared by the interface
// (IEEE 1800-2017 25.5)
interface bus_if;
  logic value;
  modport producer(output value);
endinterface
module user(bus_if.consumer bus);
endmodule
module top;
  bus_if bus();
  user u(.bus(bus));
endmodule
