// A continuous assignment of a function result to a whole unpacked array
// (the function returns the array type), as in common_cells
// cc_sub_per_hash; also with an argument that changes.
module t #(parameter int R = 2, parameter int W = 3) ();
  typedef int unsigned lst_t [R][W];
  lst_t P, Q;
  int unsigned seed = 5;
  assign P = mk(7);
  assign Q = mk(seed);
  function automatic lst_t mk(input int unsigned s);
    lst_t a;
    for (int r = 0; r < R; r++)
      for (int i = 0; i < W; i++) a[r][i] = s + r * 10 + i;
    return a;
  endfunction
  initial begin
    #1 $display("%0d %0d %0d %0d", P[0][0], P[1][2], Q[0][1], Q[1][0]);
    seed = 100;
    #1 $display("%0d %0d", Q[0][0], Q[1][2]);
  end
endmodule
