module t;
  reg d1, d2;
  wire bus;
  pullup p1(bus);
  bufif0 (bus, 1'b0, d1);
  bufif0 (bus, 1'b0, d2);
  wire nb;
  pulldown (nb);
  bufif1 (weak1, weak0) wb(nb, 1'b1, d1);
  wire [1:0] pv;
  pullup pu[1:0] (pv);
  assign pv[0] = d2;
  initial begin
    $monitor("%0t d1=%b d2=%b bus=%b nb=%b pv=%b", $time, d1, d2, bus, nb, pv);
    d1 = 1; d2 = 1;
    #1 d1 = 0;
    #1 d2 = 0;
    #1 d1 = 1;
    #1 d2 = 1'bz;
    #1 d2 = 1;
    #1 $finish;
  end
endmodule
