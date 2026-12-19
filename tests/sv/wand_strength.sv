// Strength resolution of wired-logic nets (IEEE 1800-2017 28.12.4): the
// stronger driver wins as on a wire; a 0 and a 1 of equal strength resolve
// to 0 on wand / triand and to 1 on wor / trior; with x drivers the result
// covers every outcome (0 & x is 0, 1 & x is x)
module test;
  wand a1, a2, a3, a4, a5, a6, a7;
  wor o1, o2, o3, o4, o5;
  triand ta;
  trior to;
  assign (strong0, strong1) a1 = 1'b1;  assign (pull0, pull1) a1 = 1'b0;   // St1
  assign (pull0, pull1) a2 = 1'b1;      assign (pull0, pull1) a2 = 1'b0;   // Pu0
  assign (weak0, weak1) a3 = 1'bx;      assign (weak0, weak1) a3 = 1'b0;   // We0
  assign (weak0, weak1) a4 = 1'bx;      assign (weak0, weak1) a4 = 1'b1;   // WeX
  assign (strong0, strong1) a5 = 1'bx;  assign (pull0, pull1) a5 = 1'b0;   // StX
  assign (strong0, weak1) a6 = 1'bx;    assign (weak0, strong1) a6 = 1'bx; // StX
  assign (strong0, weak1) a7 = 1'bx;    assign (strong0, strong1) a7 = 1'b0;   // St0
  assign (strong0, strong1) o1 = 1'b0;  assign (pull0, pull1) o1 = 1'b1;   // St0
  assign (pull0, pull1) o2 = 1'b1;      assign (pull0, pull1) o2 = 1'b0;   // Pu1
  assign (weak0, weak1) o3 = 1'bx;      assign (weak0, weak1) o3 = 1'b1;   // We1
  assign (weak0, weak1) o4 = 1'bx;      assign (weak0, weak1) o4 = 1'b0;   // WeX
  assign (pull0, pull1) o5 = 1'bz;      assign (weak0, weak1) o5 = 1'b1;   // We1
  assign ta = 1'b1;  assign ta = 1'b0;  assign (supply0, supply1) ta = 1'b1;  // Su1
  assign to = 1'b1;  assign to = 1'b0;  assign (weak0, weak1) to = 1'b0;      // St1
  initial #1 $display("%v %v %v %v %v %v %v | %v %v %v %v %v | %v %v",
                      a1, a2, a3, a4, a5, a6, a7, o1, o2, o3, o4, o5, ta, to);
endmodule
