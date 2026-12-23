// rejected: weak_reference of a type that is not a class (IEEE 1800-2023 8.30)
module t;
  weak_reference #(int) w = new(3);
  initial ;
endmodule
