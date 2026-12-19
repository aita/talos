package geom;
  typedef struct packed { logic [7:0] x; logic [7:0] y; } point_t;
  typedef enum logic [1:0] { N, E, S, W } dir_t;
  localparam int STEP = 3;
  function automatic point_t move(point_t p, dir_t d);
    case (d)
      N: p.y = p.y + STEP;
      S: p.y = p.y - STEP;
      E: p.x = p.x + STEP;
      default: p.x = p.x - STEP;
    endcase
    return p;
  endfunction
endpackage

module t;
  import geom::*;
  point_t p;
  dir_t d;
  typedef union packed { logic [15:0] raw; point_t pt; } view_t;
  view_t v;
  initial begin
    p = '{x: 8'd10, y: 8'd20};
    d = N;
    repeat (6) begin
      p = move(p, d);
      $display("%s x=%0d y=%0d", d.name(), p.x, p.y);
      d = d.next();
    end
    v.raw = 16'h1234;
    $display("x=%h y=%h bits=%0d", v.pt.x, v.pt.y, $bits(point_t));
    p = '{default: 8'hff};
    $display("%h", p);
    $finish;
  end
endmodule
