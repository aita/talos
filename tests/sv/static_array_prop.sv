// Static unpacked-array class properties accessed with indices through
// the class scope, an object and `this`; a bit-stream cast of an
// integral value to a dynamic array type (IEEE 1800-2017 6.24.3).
class C;
  static logic [1:0][3:0] A[2][3];
  static int B[4];
  task t(output integer value);
    A[0][0] = 1;
    this.A[1][2] = 6;
    B[3] = 9;
    value = A[0][0] + this.A[1][2] + this.B[3];
  endtask
endclass

module t;
  typedef logic [7:0] bytes_t[];
  typedef bit [3:0] nib_q[$];
  integer value;
  C c = new;
  logic [7:0] d[];
  bit [3:0] q[$];
  initial begin
    c.t(value);
    $display("%0d %0d %0d %0d", value, c.A[0][0], C::A[1][2], c.B[3]);
    c.A[1][1] = 20;
    c.B[0] = c.B[3] + 1;
    $display("%0d %0d %0d", C::A[1][1], C::B[0], $size(c.B));
    d = bytes_t'(24'h12ab34);
    $display("%0d %h %h %h", d.size(), d[0], d[1], d[2]);
    q = nib_q'(16'hbeef);
    $display("%0d %h %h", q.size(), q[0], q[3]);
  end
endmodule
