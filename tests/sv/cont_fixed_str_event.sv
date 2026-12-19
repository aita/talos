// containers whose element is a fixed-size array of string, event or enum
module top;
  string sq[$][2];
  event eq[][2];
  typedef enum {RED, GREEN, BLUE} col_t;
  col_t cq[$][2];
  col_t ca[int][2];
  string sd[][3];
  initial begin
    sq.push_back('{"ab", "c"});
    sq.push_back('{"", "xyz"});
    sq[1][0] = "q";
    $display("%p %s %0d", sq, sq[0][1], sq.size());
    cq.push_back('{RED, BLUE});
    cq[0][1] = GREEN;
    ca[5] = '{BLUE, RED};
    $display("%p %p %s", cq, ca, cq[0][1].name());
    sd = new[1];
    sd[0][2] = "end";
    $display("%p", sd);
    eq = new[2];
    fork
      @(eq[1][0]) $display("%0t got", $time);
      #2 -> eq[1][0];
    join
  end
endmodule
