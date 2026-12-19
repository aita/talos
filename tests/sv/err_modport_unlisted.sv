// rejected: only the members listed in a modport are visible through it
// (IEEE 1800-2017 25.5)
interface bus_if;
  logic visible, hidden;
  modport consumer(input visible);
endinterface
module user(bus_if.consumer bus);
  logic sample;
  assign sample = bus.hidden;
endmodule
module top;
  bus_if bus();
  user u(.bus(bus));
endmodule
