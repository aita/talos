// void'(obj.randomize() with {...}) and process::status().name()
class C;
  rand bit [7:0] a;
endclass
module t;
  C c = new;
  process p;
  initial begin
    void'(c.randomize() with { a == 42; });
    $display("a=%0d", c.a);
    fork begin p = process::self(); #5; end join_none
    #1 $display("%s", p.status().name());
    #10 $display("%s", p.status().name());
  end
endmodule
