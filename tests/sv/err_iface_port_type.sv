// rejected: the actual of an interface port is an instance of its interface
// (IEEE 1800-2017 25.3)
interface bus_if;
  logic value;
endinterface
interface other_if;
  logic value;
endinterface
module user(bus_if bus);
endmodule
module top;
  other_if bus();
  user u(.bus(bus));
endmodule
