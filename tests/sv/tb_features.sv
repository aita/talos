module t;
  typedef enum logic [2:0] { IDLE = 3'd1, RUN = 3'd2, DONE = 3'd4 } st_t;
  typedef struct packed { logic [3:0] tag; logic [11:0] val; } ent_t;
  parameter type T = logic [5:0];
  localparam int LUT [4] = '{3, 1, 4, 1};
  logic [3:0][7:0] pk;
  ent_t tab [3];
  st_t st;
  T tv;
  int seed, r, cnt;
  initial begin
    st = IDLE;
    pk = 32'hdeadbeef;
    $display("%h %h %0d", pk[1], pk[3:2], $bits(pk));
    pk[0] = 8'h11;
    $display("%h", pk);
    foreach (tab[i]) tab[i] = '{tag: 4'(i), val: 12'(LUT[i] * 100)};
    foreach (tab[i]) $write("%h:%0d ", tab[i].tag, tab[i].val);
    $display("");
    tv = '1;
    $display("%0d %0d", tv, $bits(T));
    for (int i = 0; i < 4; i++) begin
      case (st)
        IDLE: st = RUN;
        RUN: st = DONE;
        default: st = IDLE;
      endcase
      $write("%s(%0d) ", st.name(), st);
    end
    $display("");
    $display("%0d %0d", 4'b1010 ==? 4'b1x1z, 4'b1010 ==? 4'b0x1z);
    $display("%0d %0d", $countones(16'hf0f1), $clog2(1000));
    assert (pk[0] == 8'h11) else $error("pk wrong");
    cnt = 0;
    repeat (100) begin
      r = $urandom_range(10, 3);
      if (r >= 3 && r <= 10) cnt++;
    end
    $display("in range %0d", cnt);
    if (!$value$plusargs("SEED=%d", seed)) seed = 5;
    $display("seed %0d", seed);
    $finish;
  end
endmodule
