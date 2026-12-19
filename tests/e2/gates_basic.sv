module t;
  reg a, b, c, en;
  wire y_and, y_nand, y_or, y_nor, y_xor, y_xnor, y_buf, y_not, y_b2;
  wire t_b1, t_b0, t_n1, t_n0, nm, pm;
  and g1(y_and, a, b, c);
  nand g2(y_nand, a, b);
  or g3(y_or, a, b);
  nor (y_nor, a, b);
  xor g5(y_xor, a, b, c);
  xnor g6(y_xnor, a, b);
  buf g7(y_buf, y_b2, a);
  not g8(y_not, a);
  bufif1 g9(t_b1, a, en);
  bufif0 g10(t_b0, a, en);
  notif1 g11(t_n1, a, en);
  notif0 g12(t_n0, a, en);
  nmos g13(nm, a, en);
  pmos g14(pm, a, en);
  integer i;
  initial begin
    for (i = 0; i < 32; i = i + 1) begin
      {a, b, c, en} = {i[3] ? 1'bx : i[0], i[4] ? 1'bz : i[1], i[2], i[3] ^ i[0]};
      #1 $display("%b%b%b en=%b: and=%b nand=%b or=%b nor=%b xor=%b xnor=%b buf=%b%b not=%b bufif1=%b bufif0=%b notif1=%b notif0=%b nmos=%b pmos=%b",
        a, b, c, en, y_and, y_nand, y_or, y_nor, y_xor, y_xnor, y_buf, y_b2, y_not, t_b1, t_b0, t_n1, t_n0, nm, pm);
    end
  end
endmodule
