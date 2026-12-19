// enum member ranges (IEEE 1800-2017 6.19.2): name[N] declares name0 ..
// name(N-1), name[N:M] declares nameN .. nameM, counting up or down; a
// value applies to the first name
module top;
  typedef enum {start = 10, step[3], stop[5:7], down[2:0] = 40, last} e_t;
  e_t e;
  enum bit [3:0] {A[2] = 4'd3, B[1:1]} f;
  initial begin
    $display("%0d %0d %0d", start, step0, step2);
    $display("%0d %0d %0d", stop5, stop6, stop7);
    $display("%0d %0d %0d %0d", down2, down1, down0, last);
    e = e.first;
    do begin
      $write("%s=%0d ", e.name, e);
      e = e.next;
    end while (e != e.first);
    $display("");
    $display("%0d %0d %0d %s", A0, A1, B1, f.name);
  end
endmodule
