// rejected: a virtual interface cannot be a member of a union (IEEE 1800-2017 25.9)
interface bus_if;
  logic [7:0] data;
endinterface
typedef union packed {
  virtual bus_if v;
  logic [63:0] x;
} u_t;
module top;
  u_t u;
endmodule
