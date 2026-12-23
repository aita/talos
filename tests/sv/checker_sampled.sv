// always_ff in a checker: sampled variables, indexed by those of the procedure
module top;
  bit k; logic [7:0] v = 8'h35; int arr [4] = '{1, 2, 3, 4};
  // the index is the current value of the loop variable
  always @(posedge k) for (int i = 0; i < 4; i++) $display("%0d %0d %0d", i, $sampled(v[i]), $sampled(arr[i]));
  checker c(untyped v, a, event e);
    int s [4], n = 0;
    always_ff @e begin
      automatic int t = 1;
      for (int i = 0; i < 4; i++) begin
        s[i] <= a[i] * 10 + v[i];
        t = t + a[i];
      end
      n <= t;
      foreach (s[j]) if (s[j] > 40) $display("s[%0d]=%0d", j, s[j]);
    end
    final $display("%p %0d", s, n);
  endchecker
  c u(v, arr, posedge k);
  // the design changes the variables at the clock itself, before the checker
  always @(posedge k) begin v = ~v; arr[1] = arr[1] + 5; end
  initial repeat (6) #1 k = !k;
endmodule
