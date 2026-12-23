// `default :/ w` in a distribution (IEEE 1800-2023 18.5.3): the values
// without an item of their own
module t;
  class C;
    rand bit [3:0] a;
    rand byte s;
    rand bit [1:0] z;
    constraint ca { a dist {3 := 50, [4:5] :/ 25, default :/ 25}; }
    constraint cs { s dist {[0:127] :/ 1, default :/ 1}; }
    constraint cz { z dist {1 := 1, default :/ 0}; }
  endclass
  C c = new;
  int n[16], neg, k;
  initial begin
    repeat (8000) begin
      if (!c.randomize()) $display("failed");
      n[c.a]++;
      neg += c.s < 0;
      if (c.z != 1) $display("z %0d", c.z);
    end
    $display("%0d %0d %0d", n[3] > 3700 && n[3] < 4300, n[4] + n[5] > 1700 && n[4] + n[5] < 2300, neg > 3600 && neg < 4400);
    foreach (n[i]) if (n[i] == 0) $display("never %0d", i);
    // the default does not exclude a value that another constraint asks for
    if (!c.randomize() with { a == 9; }) $display("failed");
    $display("%0d", c.a);
  end
endmodule
