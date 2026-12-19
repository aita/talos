// talos-flags: --coverage
// Functional coverage report (--coverage), sampling on `@@(end task)`,
// default and illegal bins, a cross of coverpoints, option.comment,
// set_inst_name.
// Samples (op, len): (0,1) (1,5) (0,2) (2,9) (1,4)
//   cop: rd 2, wr 2 (2/2); op = 2 goes to the default bin
//   clen (at_least 2): small 2, large 3 (2/2)
//   opxlen: <rd,small> 2, <wr,large> 2 of 4; (2,9) hits no cop bin, so the
//   cross is not sampled -> 50.00
//   covergroup: (100 + 100 + 50) / 3 = 83.33
module top;
  bit [1:0] op;
  bit [3:0] len;
  int n_sent;

  task send(input bit [1:0] o, input bit [3:0] l);
    op = o;
    len = l;
    n_sent++;
  endtask

  covergroup cg_send @@(end send);
    option.comment = "bus requests";
    cop: coverpoint op {
      bins rd = {0};
      bins wr = {1};
      bins other = default;
      illegal_bins inv = {3};
    }
    clen: coverpoint len {
      option.at_least = 2;
      bins small = {[0:3]};
      bins large = {[4:15]};
    }
    opxlen: cross cop, clen;
  endgroup

  cg_send cs = new;

  initial begin
    send(0, 1);
    send(1, 5);
    send(0, 2);
    send(2, 9);
    send(1, 4);
    cs.set_inst_name("bus");
    $display("sent %0d, coverage %0.2f", n_sent, cs.get_inst_coverage());
  end
endmodule
