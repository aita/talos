// valid counterparts of the interface port rules (IEEE 1800-2017 25.3,
// 25.5): a module writes the outputs of its modport and reads its inputs;
// an output port drives an enum actual of the same enum type (23.3.3)
typedef enum logic [1:0] {IDLE, BUSY, DONE} st_t;
interface bus_if;
  logic [7:0] data;
  logic [7:0] result;
  modport producer(output data, input result);
  modport consumer(input data, output result);
endinterface
module prod(bus_if.producer b, output st_t st);
  initial begin
    st = IDLE;
    b.data = 8'd21;
    #1 st = DONE;
  end
endmodule
module cons(bus_if.consumer b);
  assign b.result = b.data * 2;
endmodule
module top;
  bus_if bus();
  st_t s;
  prod p(bus, s);
  cons c(bus);
  initial #2 $display("%0d %0d %s", bus.data, bus.result, s.name());
endmodule
