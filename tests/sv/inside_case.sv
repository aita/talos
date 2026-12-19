module t;
  logic [3:0] x;
  int hits;
  initial begin
    hits = 0;
    for (int i = 0; i < 16; i++) begin
      x = i;
      if (x inside {1, 3, [8:10]}) hits++;
      unique case (x) inside
        [0:3]: $write("a");
        [4:7]: $write("b");
        default: $write("c");
      endcase
      priority casez (x)
        4'b1???: $write("H");
        4'b01??: $write("M");
        default: $write("L");
      endcase
    end
    $display(" hits=%0d", hits);
    $finish;
  end
endmodule
