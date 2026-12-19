module t; integer i, s;
initial begin s=0; for (i=0;i<10;i++) begin if (i==3) continue; if (i==7) break; s+=i; end $display("%0d", s);
 i=0; while (i<5) i++; $display("%0d", i); i=0; do i+=2; while (i<7); $display("%0d", i);
 s=0; repeat (4) s=s+3; $display("%0d", s); end endmodule
