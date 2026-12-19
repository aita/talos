module t;
typedef enum {A,B,C} e_t;
typedef struct {int x; bit [3:0] y;} s_t;
e_t ea[2][2]; s_t sa[2][2]; string st[2][2]; real ra[2][2]; int q[$][2]; int d[2][$]; 
bit [3:0] pa[2][2]; int dsc[3:1][1:0]; int c3[2][2][2]; int one[3]; s_t s1[2]; s_t sd[2][];
int qa[2][$];
class C; int arr[2][2]; s_t st2[2][2]; int one[3]; endclass
int i;
string s;
initial begin
 ea[1][0]=B; sa[1][1].x=5; st[0][1]="hi"; ra[1][0]=1.5;
 pa[1][1]=7; dsc[3][1]=1; dsc[1][0]=9; c3[1][1][1]=8; c3[0][1][0]=4;
 d[1]={4,5}; q.push_back('{0, 18}); q.push_back('{0, 52});
 $display("%p", ea); $display("%p", sa); $display("%p", st); $display("%p", ra);
 $display("%p", d); $display("%p", q); $display("%P", pa); $display("%p", dsc);
 $display("%p", c3); $display("%p", c3[1]); i=1; $display("%p", c3[i][i]); $display("%p", dsc[3]); $display("%p",dsc[2]);
 $display("%p", sa[1]); $display("%p", sa[1][1]);
 s=$sformatf("%p|%p", c3[1], dsc); $display("%s", s);
 $display("%0p", one);
 $write("%p\n", sa);
 begin C c = new; c.arr[1][1]=3; c.one[2]=4; c.st2[0][1].x=2; $display("%p", c.one); $display("%p", c.arr); $display("%p", c.arr[1]); $display("%p", c.st2);
   $display("%s", $sformatf("%p", c.arr)); end
end endmodule
// LRM 21.2.1.7: unpacked arrays print as nested assignment patterns
module t2;
  int a[2][3]; int b[0:1]; int sd[2][]; int u[2][2];
  function automatic void f(int x[2][2]); $display("%p", x); endfunction
  string s0;
  initial begin
    foreach (a[i, j]) a[i][j] = i*10 + j;
    b = '{5, 6};
    $display("%p", a); $display("%p", b); $display("%p", a[1]);
    $display("%s", $sformatf("%p", a));
    sd[0] = new[2]; sd[0][1] = 3; $display("%p", sd);
    u = '{'{1, 2}, '{3, 4}};
    f(u); $display("%0d %p", 5, u);
    $swrite(s0, "%p", u); $display(s0);
  end
endmodule
