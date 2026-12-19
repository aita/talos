// an input port connected to a constant holds the value when time-zero
// processes of the instance read it (ivtest sv_vif_port)
interface bus_if;
  int id = 0;
endinterface
module sub(bus_if p, input int id);
  virtual bus_if v;
  initial begin
    v = p;
    $display("%m id=%0d", id);
    v.id = id;
  end
endmodule
module top;
  bus_if a();
  bus_if arr[2]();
  sub s0(a, 1);
  sub s1(arr[0], 2);
  virtual bus_if vif;
  initial begin
    #1;
    vif = a;
    $display("%0d %0d %0d", vif.id, a.id, arr[0].id);
    vif = arr[0];
    $display("%0d", vif.id);
  end
endmodule
