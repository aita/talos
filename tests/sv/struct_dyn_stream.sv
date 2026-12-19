// Streaming a struct holding containers (11.4.14, 6.24.3): member by
// member, a dynamic array or queue member element by element; unpacked
// greedily (the first dynamic member takes what the fixed-size members
// after it leave, later ones are left empty); bit-stream casts.
module t;
  typedef struct { byte hdr; byte pl[$]; byte crc; } pkt_t;
  typedef struct { pkt_t p; shortint d[]; } wrap_t;
  pkt_t p, r, arr[2];
  wrap_t w, w2;
  byte bytes[$];
  bit [7:0] fixed[4];
  logic [31:0] v;
  initial begin
    p.hdr = 8'hA1;
    p.pl = '{8'h01, 8'h02, 8'h03};
    p.crc = 8'hFF;
    bytes = {>>{p}};
    $display("1: %p", bytes);
    bytes = {<<8{p}};
    $display("2: %p", bytes);
    // unpack: the queue member takes what the fixed members after it leave
    bytes = '{8'h10, 8'h20, 8'h30, 8'h40, 8'h50};
    {>>{r}} = bytes;
    $display("3: %h %p %h", r.hdr, r.pl, r.crc);
    r = {>>{bytes, 8'h60}};
    $display("4: %h %p %h", r.hdr, r.pl, r.crc);
    w.p = p;
    w.d = '{16'h1234, 16'h5678};
    bytes = {>>{w}};
    $display("5: %p", bytes);
    {>>{w2}} = {>>{bytes}};
    $display("6: %h %p %h %p", w2.p.hdr, w2.p.pl, w2.p.crc, w2.d);
    arr[0] = p;
    arr[1].hdr = 8'h11; arr[1].crc = 8'h22;
    bytes = {>>{arr}};
    $display("7: %p", bytes);
    // a fixed-size stream out of a struct with a queue
    p.pl = '{8'hB2, 8'hC3};
    v = {>>{p}};
    $display("8: %h", v);
  end
endmodule
