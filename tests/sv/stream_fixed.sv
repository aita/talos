// streaming into fixed-size unpacked arrays (as a target of = and as the
// item of a streaming target); descending arrays correspond left to right
module t;
  logic [31:0] w;
  byte q[$]; byte d[]; byte f[4]; byte h[3:0];
  bit [7:0] pk [4];
  logic [3:0] nib[3];
  initial begin
    w = 32'hAABBCCDD;
    q = {>>{w}}; $display("%p", q);
    d = {<<8{w}}; $display("%p", d);
    w = {>>{q}}; $display("%h", w);
    q.push_back(8'h11);
    {>>{w}} = q; $display("%h", w);
    f = {>>{w}}; $display("%p", f);
    h = {>>{w}}; $display("%p %h", h, h[3]);
    f = {<<8{w}}; $display("%p", f);
    {<<8{f}} = 32'h01020304; $display("%p", f);
    {>>{f}} = 40'h0102030405; $display("%p", f);
    {<<{f}} = 32'h80000001; $display("%p", f);
    w = {>>{f}}; $display("%h", w);
    nib = {>>{8'hAB}}; $display("%p", nib);
    {>>{f}} = q; $display("%p", f);
    {<<8{f}} = q; $display("%p", f);
    f <= {>>{32'h11223344}}; #1 $display("%p", f);
  end
  byte h2[3:0], g[0:3], r[$];
  initial begin
    #2;
    h2 = '{8'h01, 8'h02, 8'h03, 8'h04};
    r = h2; $display("%p h2[3]=%0d", r, h2[3]);
    g = h2; $display("g[0]=%0d", g[0]);
    h2 = r; $display("h2[3]=%0d h2[0]=%0d", h2[3], h2[0]);
    $display("%p %p", h2.find_first_index with (item == 1), h2.find_index with (item.index < 2));
    w = {>>{h2}}; $display("%h", w);
  end
endmodule
