// unique constraints on fixed-size arrays declared in a module and on
// array properties, with std::randomize and obj.randomize
module top;
  bit [2:0] a[4];
  int b[2:0];
  bit [3:0] c;
  logic [1:0] m[2][2];
  class K;
    rand bit [2:0] x[5];
    rand bit [2:0] y;
    constraint u { unique {x, y}; }
  endclass
  function automatic bit dup8(int v[$]);
    foreach (v[i]) foreach (v[j]) if (i < j && v[i] == v[j]) return 1;
    return 0;
  endfunction
  initial begin
    K k = new;
    int bad, q[$];
    repeat (200) begin
      if (!std::randomize(a) with { unique {a}; }) bad++;
      q = '{a[0], a[1], a[2], a[3]};
      bad += dup8(q);
      if (!std::randomize(b, c) with { unique {b, c}; foreach (b[i]) b[i] inside {[0:3]}; c < 4; }) bad++;
      q = '{b[0], b[1], b[2], c};
      bad += dup8(q);
      if (!std::randomize(m) with { unique {m}; }) bad++;
      q = '{m[0][0], m[0][1], m[1][0], m[1][1]};
      bad += dup8(q);
      if (!k.randomize()) bad++;
      q = '{k.x[0], k.x[1], k.x[2], k.x[3], k.x[4], k.y};
      bad += dup8(q);
    end
    $display("unique bad=%0d", bad);
  end
endmodule
