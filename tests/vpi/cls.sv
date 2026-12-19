// Design for the VPI test cls_vpi.c: class variables, class objects, their
// properties and class definitions as VPI objects (IEEE 1800-2017 37.29);
// a string variable longer than 2048 characters read and written as
// vpiStringVal.
class Base;
  int id = 7;
  string tag = "base";
endclass
class Node extends Base;
  logic [7:0] data = 8'hA5;
  real weight = 1.5;
  Node next;
  int q[$];
endclass
module top;
  Node head, tail, none;
  int plain = 3;
  string long_s;
  initial begin
    for (int i = 0; i < 1000; i++) long_s = {long_s, $sformatf("%05d", i)};
    head = new;
    tail = new;
    head.id = 42;
    head.tag = "head";
    head.next = tail;
    tail.data = 8'h3C;
    #1 $cls_show;
    #1 $display("sv: head.id=%0d tag=%s data=%h weight=%g", head.id, head.tag, head.data, head.weight);
    $cls_poke;
    $display("sv: head.id=%0d tag=%s data=%h weight=%g tail.data=%h", head.id, head.tag, head.data, head.weight, head.next.data);
    $cls_long;
    $display("sv: long_s len=%0d %s", long_s.len(), long_s.substr(99997, 99999));
    $finish;
  end
endmodule
