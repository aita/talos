module t;
  integer s2;
  integer seed, i, x;
  initial begin
    seed = 5;
    for (i = 0; i < 3; i = i + 1) begin x = $random(seed); $display("%0d %0d", x, seed); end
    for (i = 0; i < 3; i = i + 1) $display("%0d", $random);
    for (i = 0; i < 3; i = i + 1) $display("u %0d", $urandom);
    seed = 1;
    for (i = 0; i < 4; i = i + 1) $display("d %0d %0d %0d %0d", $dist_uniform(seed, 0, 100), $dist_normal(seed, 50, 10), $dist_exponential(seed, 20), $dist_poisson(seed, 7));
    for (i = 0; i < 3; i = i + 1) $display("e %0d %0d %0d", $dist_chi_square(seed, 3), $dist_t(seed, 4), $dist_erlang(seed, 3, 10));
    for (i = 0; i < 3; i = i + 1) $display("u %0d %0d", $urandom, $urandom_range(10, 3));
    s2 = 7;
    for (i = 0; i < 3; i = i + 1) $display("us %0d %0d", $urandom(s2), s2);
    s2 = -3;
    for (i = 0; i < 4; i = i + 1) $display("dn %0d %0d %0d", $dist_uniform(s2, -10, 10), $dist_normal(s2, -5, 3), $dist_uniform(s2, 5, 5), s2);
  end
endmodule
