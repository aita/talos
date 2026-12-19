// a protected member used outside its class hierarchy is an error
class A;
  protected int prot;
  local int secret;
endclass
module t;
  A a;
  int x;
  initial begin
    a = new;
    x = a.prot;
  end
endmodule
