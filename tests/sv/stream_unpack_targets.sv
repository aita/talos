// streaming into several targets including dynamic arrays, queues and
// fixed-size arrays, and `with [range]` items (IEEE 1800-2017 11.4.14.4)
module top;
  int i_header = 12, i_len = 5, i_crc = 42;
  byte i_data[];
  int o_header, o_len, o_crc;
  byte o_data[];
  byte q[$];
  byte fx[4];
  shortint s;
  initial begin
    byte pkt[$];
    i_data = new[5];
    foreach (i_data[i]) i_data[i] = i + 1;
    pkt = {<< 8 {i_header, i_len, i_crc, i_data}};
    $display("%0d bytes", pkt.size());
    {<< 8 {o_header, o_len, o_crc, o_data}} = pkt;
    $display("%0d %0d %0d %p", o_header, o_len, o_crc, o_data);
    // a dynamic array in the middle takes all but the fixed bits after it
    pkt = {>> 8 {i_header, i_len, i_data, i_crc}};
    {>> 8 {o_header, o_len, o_data, o_crc}} = pkt;
    $display("%0d %0d %0d %p", o_header, o_len, o_crc, o_data);
    // with [range]: the size comes from a target unpacked before
    i_len = 3;
    pkt = {>> byte {i_header, i_len, i_data with [0 +: i_len], i_crc}};
    $display("%0d bytes", pkt.size());
    {>> byte {o_header, o_len, o_data with [0 +: o_len], o_crc}} = pkt;
    $display("%0d %0d %0d %p", o_header, o_len, o_crc, o_data);
    // a queue, a fixed-size array and a range of it
    {>> {s, q, fx}} = 64'h0102_0304_0506_0708;
    $display("%h %p %p", s, q, fx);
    fx = '{0, 0, 0, 0};
    {>> {s, fx with [1:2]}} = 32'hAAAA_1122;
    $display("%h %p", s, fx);
  end
endmodule

// streaming whole fixed-size arrays as the source of an unpack, and into
// or out of multi-dimensional unpacked arrays
module top2;
  byte f[4];
  byte g[4] = '{1, 2, 3, 4};
  byte m[2][2];
  int x;
  initial begin
    {>>{f}} = g;
    $display("%p", f);
    {<<8{f}} = g;
    $display("%p", f);
    {>>{m}} = 32'h0a0b0c0d;
    $display("%p", m);
    x = {>>{m}};
    $display("%h", x);
    {>>{m}} = g;
    $display("%p", m);
  end
endmodule
