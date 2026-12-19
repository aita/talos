// Strength through MOS switches and gates (IEEE 1800-2017 §28.9, §28.13);
// expected output derived by hand (iverilog drives MOS outputs at strong
// strength and gives notif0 with an unknown control StX):
// - nmos / pmos / cmos pass the strength of the data input, supply as strong
// - rnmos / rpmos / rcmos reduce it: supply, strong -> pull -> weak ->
//   medium -> small -> small
// - an unknown control gives H / L (the value or high impedance)
// - notif1 / notif0 invert the data; a trireg keeps its charge (medium)
module t;
  reg d, c, en;
  supply1 vdd;
  supply0 gnd;
  wire pu, we;
  assign (pull0, pull1) pu = d;
  assign (weak0, weak1) we = d;
  wire o1, o2, o3, o4, o5, o6, o7, o8, o9, o10;
  nmos (o1, d, c);
  rnmos (o2, d, c);
  rnmos (o3, pu, c);
  rnmos (o4, we, c);
  nmos (o5, vdd, c);
  rpmos (o6, vdd, c);
  rcmos (o7, gnd, c, ~c);
  notif1 (o8, d, c);
  notif0 (o9, d, c);
  pmos (o10, pu, c);
  wire m1, m2, m3;
  rnmos (m1, we, 1'b1);
  rnmos (m2, m1, 1'b1);
  rnmos (m3, m2, 1'b1);
  wire [1:0] mv;
  cmos (mv[1], pu, c, 1'b1);
  rnmos (mv[0], mv[1], 1'b1);
  trireg tr;
  bufif1 (tr, d, en);
  initial begin
    d = 1; c = 1; en = 1;
    #1 $display("%v %v %v %v %v %v %v %v %v %v | %v %v %v %v | %v", o1, o2, o3, o4, o5, o6, o7, o8, o9, o10, m1, m2, m3, mv, tr);
    c = 1'bx; en = 0;
    #1 $display("%v %v %v %v %v %v %v %v %v %v | %v %v %v %v | %v", o1, o2, o3, o4, o5, o6, o7, o8, o9, o10, m1, m2, m3, mv, tr);
    d = 0; c = 0; en = 1;
    #1 $display("%v %v %v %v %v %v %v %v %v %v | %v %v %v %v | %v", o1, o2, o3, o4, o5, o6, o7, o8, o9, o10, m1, m2, m3, mv, tr);
    d = 1'bx; c = 1; en = 0;
    #1 $display("%v %v %v %v %v %v %v %v %v %v | %v %v %v %v | %v", o1, o2, o3, o4, o5, o6, o7, o8, o9, o10, m1, m2, m3, mv, tr);
  end
endmodule
