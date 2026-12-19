// an associative array indexed by an unpacked struct holding a container:
// keys are compared by value (IEEE 1800-2017 7.8.1)
module top;
  typedef struct { byte B; int I[*]; } Unpkt;
  int arr [ Unpkt ];
  Unpkt k1, k2;
  initial begin
    k1.B = 1; k1.I[5] = 6;
    k2 = k1;
    arr[k1] = 10;
    k2.I[5] = 6;
    $display("%0d %0d", arr.exists(k2), arr.num());
    k2.I[6] = 1;
    arr[k2] = 20;
    $display("%0d %0d", arr.exists(k2), arr.num());
    foreach (arr[k]) $display("%p -> %0d", k, arr[k]);
    $display("%p", arr);
  end
endmodule
