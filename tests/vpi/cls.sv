// Design for the VPI test cls_vpi.c: class variables, class objects, their
// properties and class definitions as VPI objects (IEEE 1800-2017 37.29).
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
  initial begin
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
    $finish;
  end
endmodule
