// Bit-stream casts to and from a struct holding queues (6.24.3).
module t;
  typedef struct { byte hdr; byte pl[$]; byte pl2[$]; } p_t;
  p_t p, p2;
  byte b[$];
  bit [31:0] w;
  initial begin
    for (int i = 0; i < 2; i++) begin
      p = p_t'(16'h1234 + i);
      $display("%p", p);
    end
    p.pl2 = '{5};
    {>>{p}} = 24'h010203;
    $display("%p", p);
    p2.pl = '{1, 2, 3};
    w = {>>{p2}};
    $display("%h", w);
  end
endmodule
