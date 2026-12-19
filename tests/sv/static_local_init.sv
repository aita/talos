// Initializers of static variables run once; automatic variables declared
// in blocks get a fresh instance on each entry (IEEE 1800-2017 6.21, 13.3.1)
module top;
  task static count(output int r);
    int a = 0;
    a++;
    r = a;
  endtask

  function int fcount();
    int b = 10;
    b++;
    return b;
  endfunction

  integer total = 0;

  // overlapping calls of a static task: separate automatic block variables
  task run(input integer value);
    begin : local_vars
      automatic integer saved = value;
      automatic integer arr[0:3];
      if (arr[1] !== 32'bx) $display("arr not reset");
      arr[1] = value;
      #5;
      if (arr[1] != saved) $display("shared storage");
      total = total + saved;
    end
  endtask

  int n = 0;
  initial begin
    int r;
    repeat (3) begin
      count(r);
      $display("count %0d", r);
    end
    $display("fcount %0d %0d", fcount(), fcount());
    repeat (3) begin
      int s = 5;
      automatic int z;
      automatic logic [3:0] u;
      automatic int h = n * 2;
      $display("s=%0d z=%0d u=%b h=%0d", s, z, u, h);
      s++;
      z = 7;
      u = 0;
      n++;
    end
    fork
      run(1);
      begin
        #1;
        run(2);
      end
    join
    run(4);
    $display("total %0d", total);
  end
endmodule
