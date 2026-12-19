// randsequence (18.17): sequences, weighted alternatives, if / case /
// repeat production statements, rand join, break / return, arguments
// and production values
module t;
  int x;
  string s;
  int hits[2];

  function automatic int seq();
    int r;
    randsequence (main)
      main : a b c;
      a : { r = r * 10 + 1; };
      b : { r = r * 10 + 2; };
      c : { r = r * 10 + 3; };
    endsequence
    return r;
  endfunction

  task automatic stmts(int sel);
    s = "";
    randsequence ()
      top : pick rep join_ab tail;
      pick : if (sel > 1) big else small;
      big : case (sel)
          2, 3 : two;
          default : many;
        endcase;
      two : { s = {s, "two "}; };
      many : { s = {s, "many "}; };
      small : { s = {s, "small "}; };
      rep : repeat (sel) dot;
      dot : { s = {s, "."}; };
      join_ab : rand join (0.5) ja jb;
      ja : { s = {s, " a"}; };
      jb : { s = {s, " b"}; };
      tail : { #1 s = {s, " t"}; };
    endsequence
  endtask

  function automatic int aborts(int mode);
    int r = 0;
    randsequence (main)
      main : first second third;
      first : { r += 1; };
      second : { for (int i = 0; i < 5; i++) begin if (i == 2) break; r += 10; end
                 if (mode == 1) return; r += 100; if (mode == 2) break; r += 1000; };
      third : { r += 10000; };
    endsequence
    return r;
  endfunction

  function automatic int values();
    int r;
    randsequence (main)
      main : num add(num, 3) add3 { r = num * 100 + add3; };
      int num : { return 7; };
      void add(int a, int b = 1) : { r = a + b; };
      int add3 : seven := 0 | seven := 1 { return 42; };
      void seven : { r = r + 0; };
    endsequence
    return r;
  endfunction

  initial begin
    $display("seq %0d", seq());
    stmts(1); $display("[%s]", s);
    stmts(3); $display("[%s]", s);
    stmts(5); $display("[%s]", s);
    $display("aborts %0d %0d %0d", aborts(0), aborts(1), aborts(2));
    $display("values %0d", values());
    for (int i = 0; i < 2000; i++)
      randsequence (m)
        m : p0 := 1 | p1 := 3 | never := 0;
        p0 : { hits[0]++; };
        p1 : { hits[1]++; };
        never : { $display("never"); };
      endsequence
    $display("weights %0d %0d", hits[0] > 350 && hits[0] < 650, hits[0] + hits[1]);
  end
endmodule
