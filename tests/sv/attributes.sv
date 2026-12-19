// Attribute instances (* ... *) in many legal positions are accepted and
// ignored (IEEE 1800-2017 5.12); (*) / ( * ) stay implicit event lists.
(* top_attr, note = "a *) b" *)
module sub((* port_attr *) input [3:0] i, output [3:0] o);
  assign o = i + (* mode = "cla" *) 4'd1;
endmodule

(* optimize_power = 1 *) module top;
  (* fsm_state *) logic [3:0] a;
  (* fsm_state = 1,
     keep *) logic [3:0] b, y;
  logic c;
  (* inst_attr *) sub u(.i(a), .o(y));
  always @(*) c = a[0];
  always @( * ) b = a ? (* no_glitch *) a : 4'd0;
  (* ivl_synthesis_off *)
  initial begin
    (* full_case, parallel_case *)
    case (a)
      default : a = 4'd5;
    endcase
    (* s *) a = 4'd3;
    #1 $display("%0d %0d %0d %b", a, b, y, c);
  end
endmodule
