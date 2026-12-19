// 5-stage pipelined MIPS32 (little-endian) core: IF ID EX MEM WB.
// - real MIPS branch delay slots: branches / jumps resolve in EX; the delay-slot instruction (in ID at
//   that time) always executes, only the wrong-path fetch is squashed. Links (jal/jalr/bal/bltzal/bgezal) = pc+8.
// - forwarding from MEM and WB, one-cycle stall on load-use
// - HI/LO: single-cycle mult/multu/madd/maddu/msub/msubu, 33-cycle iterative div/divu; any HI/LO
//   instruction in ID waits (stall) while a divide is running
// - imem and dmem are separate (Harvard), word-organised and read synchronously (FPGA block RAM).
//   dmem has byte enables (lb/lbu/lh/lhu/sb/sh). dmem is decoded from address bits [DW+1:2] only,
//   so it mirrors through the address space; the C linker script places it at 0x10000000.
// - MMIO (address[31:16] == 16'hFFFF), out_kind = address[4:2]:
//     sw 0xFFFF0000 print int    sw 0xFFFF0004 print char    sw 0xFFFF0008 halt
//     sw 0xFFFF0010 UART TX data (low byte)                  lw 0xFFFF0014 UART status (bit0 = tx busy)
module mips_cpu #(
  parameter int IMEM_WORDS = 4096,
  parameter int DMEM_WORDS = 4096,
  parameter IMEM_FILE = "prog.hex",
  parameter DMEM_FILE = ""
) (
  input  logic        clk,
  input  logic        rst,
  input  logic        uart_busy,
  output logic        halted,
  output logic        out_valid,
  output logic [2:0]  out_kind,     // 0 = int, 1 = char, 2 = halt, 4 = uart byte
  output logic [31:0] out_data,
  output logic [31:0] instret
);
  localparam int IW = $clog2(IMEM_WORDS);
  localparam int DW = $clog2(DMEM_WORDS);

  // ALU ops
  localparam logic [3:0] A_ADD = 4'd0, A_SUB = 4'd1, A_AND = 4'd2, A_OR = 4'd3, A_XOR = 4'd4, A_NOR = 4'd5,
                         A_SLT = 4'd6, A_SLTU = 4'd7, A_SLL = 4'd8, A_SRL = 4'd9, A_SRA = 4'd10, A_LUI = 4'd11,
                         A_MUL = 4'd12, A_CLZ = 4'd13, A_MFHI = 4'd14, A_MFLO = 4'd15;
  // branch kinds
  localparam logic [2:0] B_NONE = 3'd0, B_EQ = 3'd1, B_NE = 3'd2, B_LEZ = 3'd3, B_GTZ = 3'd4, B_LTZ = 3'd5, B_GEZ = 3'd6;
  // HI/LO ops
  localparam logic [3:0] H_NONE = 4'd0, H_MULT = 4'd1, H_MULTU = 4'd2, H_DIV = 4'd3, H_DIVU = 4'd4, H_MTHI = 4'd5,
                         H_MTLO = 4'd6, H_MADD = 4'd7, H_MADDU = 4'd8, H_MSUB = 4'd9, H_MSUBU = 4'd10;

  logic [31:0] imem [IMEM_WORDS];
  logic [31:0] dmem [DMEM_WORDS];
  logic [31:0] rf [32];
  initial begin
    $readmemh(IMEM_FILE, imem);
    if (DMEM_FILE != "") $readmemh(DMEM_FILE, dmem);
  end

  // ---------------- IF / ID
  logic [31:0] pc;
  logic [31:0] id_pc, id_instr;
  logic        id_valid;

  logic [5:0]  id_op, id_funct;
  logic [4:0]  id_rs, id_rt, id_rd, id_shamt;
  logic [15:0] id_imm16;
  assign id_op    = id_instr[31:26];
  assign id_rs    = id_instr[25:21];
  assign id_rt    = id_instr[20:16];
  assign id_rd    = id_instr[15:11];
  assign id_shamt = id_instr[10:6];
  assign id_funct = id_instr[5:0];
  assign id_imm16 = id_instr[15:0];

  logic        id_regwrite, id_memread, id_memwrite, id_lu, id_imm, id_jump, id_jr, id_link, id_uses_rt;
  logic        id_shvar, id_movz, id_movn, id_clo, id_mulu, id_hilo_rd;
  logic [1:0]  id_msize;
  logic [2:0]  id_br;
  logic [3:0]  id_hilo;
  logic [4:0]  id_dst;
  logic [3:0]  id_aluop;
  logic [31:0] id_immext;

  always_comb begin
    id_regwrite = 1'b0; id_memread = 1'b0; id_memwrite = 1'b0; id_lu = 1'b0; id_imm = 1'b0;
    id_jump = 1'b0; id_jr = 1'b0; id_link = 1'b0; id_uses_rt = 1'b0;
    id_shvar = 1'b0; id_movz = 1'b0; id_movn = 1'b0; id_clo = 1'b0; id_mulu = 1'b0; id_hilo_rd = 1'b0;
    id_msize = 2'd2; id_br = B_NONE; id_hilo = H_NONE;
    id_dst = id_rd; id_aluop = A_ADD;
    id_immext = {{16{id_imm16[15]}}, id_imm16};
    case (id_op)
      6'h00: begin
        id_uses_rt = 1'b1; id_regwrite = 1'b1;
        case (id_funct)
          6'h00: id_aluop = A_SLL;
          6'h02: id_aluop = A_SRL;
          6'h03: id_aluop = A_SRA;
          6'h04: begin id_aluop = A_SLL; id_shvar = 1'b1; end
          6'h06: begin id_aluop = A_SRL; id_shvar = 1'b1; end
          6'h07: begin id_aluop = A_SRA; id_shvar = 1'b1; end
          6'h08: begin id_jr = 1'b1; id_regwrite = 1'b0; end                       // jr
          6'h09: begin id_jr = 1'b1; id_link = 1'b1; end                           // jalr rd, rs
          6'h0a: begin id_movz = 1'b1; id_aluop = A_OR; end                        // movz: rd = rs | 0
          6'h0b: begin id_movn = 1'b1; id_aluop = A_OR; end
          6'h10: begin id_aluop = A_MFHI; id_hilo_rd = 1'b1; end
          6'h11: begin id_regwrite = 1'b0; id_hilo = H_MTHI; end
          6'h12: begin id_aluop = A_MFLO; id_hilo_rd = 1'b1; end
          6'h13: begin id_regwrite = 1'b0; id_hilo = H_MTLO; end
          6'h18: begin id_regwrite = 1'b0; id_hilo = H_MULT; end
          6'h19: begin id_regwrite = 1'b0; id_hilo = H_MULTU; id_mulu = 1'b1; end
          6'h1a: begin id_regwrite = 1'b0; id_hilo = H_DIV; end
          6'h1b: begin id_regwrite = 1'b0; id_hilo = H_DIVU; end
          6'h20, 6'h21: id_aluop = A_ADD;
          6'h22, 6'h23: id_aluop = A_SUB;
          6'h24: id_aluop = A_AND;
          6'h25: id_aluop = A_OR;
          6'h26: id_aluop = A_XOR;
          6'h27: id_aluop = A_NOR;
          6'h2a: id_aluop = A_SLT;
          6'h2b: id_aluop = A_SLTU;
          default: id_regwrite = 1'b0;
        endcase
        // movz/movn read the OR of rs and $zero: make the ALU see b = 0
        if (id_funct == 6'h0a || id_funct == 6'h0b) begin id_imm = 1'b1; id_immext = 32'd0; end
      end
      6'h01: begin                                                                 // REGIMM
        id_br = id_rt[0] ? B_GEZ : B_LTZ;
        if (id_rt[4]) begin id_link = 1'b1; id_regwrite = 1'b1; id_dst = 5'd31; end  // bltzal / bgezal / bal
      end
      6'h1c: begin                                                                 // SPECIAL2
        id_uses_rt = 1'b1;
        case (id_funct)
          6'h00: id_hilo = H_MADD;
          6'h01: begin id_hilo = H_MADDU; id_mulu = 1'b1; end
          6'h02: begin id_regwrite = 1'b1; id_aluop = A_MUL; end
          6'h04: id_hilo = H_MSUB;
          6'h05: begin id_hilo = H_MSUBU; id_mulu = 1'b1; end
          6'h20: begin id_regwrite = 1'b1; id_aluop = A_CLZ; end
          6'h21: begin id_regwrite = 1'b1; id_aluop = A_CLZ; id_clo = 1'b1; end
          default: ;
        endcase
      end
      6'h08, 6'h09: begin id_regwrite = 1'b1; id_imm = 1'b1; id_dst = id_rt; id_aluop = A_ADD; end
      6'h0a: begin id_regwrite = 1'b1; id_imm = 1'b1; id_dst = id_rt; id_aluop = A_SLT; end
      6'h0b: begin id_regwrite = 1'b1; id_imm = 1'b1; id_dst = id_rt; id_aluop = A_SLTU; end
      6'h0c: begin id_regwrite = 1'b1; id_imm = 1'b1; id_dst = id_rt; id_aluop = A_AND; id_immext = {16'h0, id_imm16}; end
      6'h0d: begin id_regwrite = 1'b1; id_imm = 1'b1; id_dst = id_rt; id_aluop = A_OR;  id_immext = {16'h0, id_imm16}; end
      6'h0e: begin id_regwrite = 1'b1; id_imm = 1'b1; id_dst = id_rt; id_aluop = A_XOR; id_immext = {16'h0, id_imm16}; end
      6'h0f: begin id_regwrite = 1'b1; id_imm = 1'b1; id_dst = id_rt; id_aluop = A_LUI; end
      6'h20, 6'h21, 6'h23, 6'h24, 6'h25: begin                                    // lb lh lw lbu lhu
        id_regwrite = 1'b1; id_imm = 1'b1; id_dst = id_rt; id_memread = 1'b1;
        id_msize = id_op[1:0] == 2'b11 ? 2'd2 : {1'b0, id_op[0]}; id_lu = id_op[2];
      end
      6'h28, 6'h29, 6'h2b: begin                                                  // sb sh sw
        id_imm = 1'b1; id_memwrite = 1'b1; id_uses_rt = 1'b1;
        id_msize = id_op[1:0] == 2'b11 ? 2'd2 : {1'b0, id_op[0]};
      end
      6'h04: begin id_br = B_EQ; id_uses_rt = 1'b1; end
      6'h05: begin id_br = B_NE; id_uses_rt = 1'b1; end
      6'h06: id_br = B_LEZ;
      6'h07: id_br = B_GTZ;
      6'h02: id_jump = 1'b1;
      6'h03: begin id_jump = 1'b1; id_link = 1'b1; id_regwrite = 1'b1; id_dst = 5'd31; end
      default: ;
    endcase
  end

  // register file read with write-first bypass from WB
  logic        wb_regwrite, wb_memread;
  logic [4:0]  wb_dst;
  logic [31:0] wb_alu, wb_load, wb_val;
  assign wb_val = wb_memread ? wb_load : wb_alu;

  logic [31:0] id_rsval, id_rtval;
  assign id_rsval = (id_rs == 5'd0) ? 32'd0 : (wb_regwrite && wb_dst == id_rs) ? wb_val : rf[id_rs];
  assign id_rtval = (id_rt == 5'd0) ? 32'd0 : (wb_regwrite && wb_dst == id_rt) ? wb_val : rf[id_rt];

  // ---------------- ID / EX registers
  logic        ex_valid, ex_regwrite, ex_memread, ex_memwrite, ex_lu, ex_imm, ex_jump, ex_jr, ex_link;
  logic        ex_shvar, ex_movz, ex_movn, ex_clo, ex_mulu;
  logic [1:0]  ex_msize;
  logic [2:0]  ex_br;
  logic [3:0]  ex_hilo, ex_aluop;
  logic [31:0] ex_pc, ex_rsval, ex_rtval, ex_immext;
  logic [4:0]  ex_rs, ex_rt, ex_dst, ex_shamt;
  logic [25:0] ex_jidx;

  // ---------------- HI/LO + divider state
  logic [31:0] hi, lo;
  logic        div_busy, div_negq, div_negr;
  logic [5:0]  div_cnt;
  logic [31:0] div_q, div_d, div_r;

  // ---------------- hazards
  logic stall, stall_load, stall_hilo, id_uses_hilo;
  assign id_uses_hilo = id_hilo != H_NONE || id_hilo_rd;
  assign stall_load = ex_valid && ex_memread && ex_dst != 5'd0 &&
                      (ex_dst == id_rs || (id_uses_rt && ex_dst == id_rt));
  assign stall_hilo = id_uses_hilo && (div_busy || (ex_valid && (ex_hilo == H_DIV || ex_hilo == H_DIVU)));
  assign stall = id_valid && (stall_load || stall_hilo);

  // ---------------- EX
  logic        mem_valid, mem_regwrite, mem_memread, mem_lu, mem_mmio_wr, mem_mmio_rd;
  logic [1:0]  mem_msize;
  logic [4:0]  mem_dst;
  logic [31:0] mem_alu, mem_storeval, mem_rdata, mem_iordata;

  logic [31:0] ex_a, ex_breg, ex_b, ex_y, ex_result, ex_target;
  logic        ex_taken, ex_cond, ex_wen;
  logic [4:0]  ex_sh;
  assign ex_a    = (mem_regwrite && mem_dst != 5'd0 && mem_dst == ex_rs) ? mem_alu :
                   (wb_regwrite  && wb_dst  != 5'd0 && wb_dst  == ex_rs) ? wb_val  : ex_rsval;
  assign ex_breg = (mem_regwrite && mem_dst != 5'd0 && mem_dst == ex_rt) ? mem_alu :
                   (wb_regwrite  && wb_dst  != 5'd0 && wb_dst  == ex_rt) ? wb_val  : ex_rtval;
  assign ex_b    = ex_imm ? ex_immext : ex_breg;
  assign ex_sh   = ex_shvar ? ex_a[4:0] : ex_shamt;

  // shared 33x33 signed multiplier (mul / mult / multu / madd* / msub*)
  logic signed [32:0] mul_a, mul_b;
  logic signed [65:0] mul_full;
  logic [63:0] prod;
  assign mul_a    = {!ex_mulu && ex_a[31], ex_a};
  assign mul_b    = {!ex_mulu && ex_breg[31], ex_breg};
  assign mul_full = mul_a * mul_b;
  assign prod     = mul_full[63:0];

  // count leading zeros (clz) / ones (clo)
  logic [31:0] clz_x;
  logic [5:0]  clz_n;
  assign clz_x = ex_clo ? ~ex_a : ex_a;
  always_comb begin
    clz_n = 6'd32;
    for (int i = 0; i < 32; i++) if (clz_x[i]) clz_n = 31 - i;
  end

  always_comb begin
    case (ex_aluop)
      A_ADD:  ex_y = ex_a + ex_b;
      A_SUB:  ex_y = ex_a - ex_b;
      A_AND:  ex_y = ex_a & ex_b;
      A_OR:   ex_y = ex_a | ex_b;
      A_XOR:  ex_y = ex_a ^ ex_b;
      A_NOR:  ex_y = ~(ex_a | ex_b);
      A_SLT:  ex_y = {31'd0, $signed(ex_a) < $signed(ex_b)};
      A_SLTU: ex_y = {31'd0, ex_a < ex_b};
      A_SLL:  ex_y = ex_breg << ex_sh;
      A_SRL:  ex_y = ex_breg >> ex_sh;
      A_SRA:  ex_y = $signed(ex_breg) >>> ex_sh;
      A_LUI:  ex_y = {ex_immext[15:0], 16'd0};
      A_MUL:  ex_y = prod[31:0];
      A_CLZ:  ex_y = {26'd0, clz_n};
      A_MFHI: ex_y = hi;
      A_MFLO: ex_y = lo;
      default: ex_y = 32'd0;
    endcase
  end

  assign ex_result = ex_link ? ex_pc + 32'd8 : ex_y;
  always_comb begin
    case (ex_br)
      B_EQ:    ex_cond = ex_a == ex_breg;
      B_NE:    ex_cond = ex_a != ex_breg;
      B_LEZ:   ex_cond = ex_a[31] || ex_a == 32'd0;
      B_GTZ:   ex_cond = !ex_a[31] && ex_a != 32'd0;
      B_LTZ:   ex_cond = ex_a[31];
      B_GEZ:   ex_cond = !ex_a[31];
      default: ex_cond = 1'b0;
    endcase
  end
  assign ex_taken  = ex_valid && (ex_cond || ex_jump || ex_jr);
  assign ex_target = ex_jr   ? ex_a :
                     ex_jump ? {ex_pc[31:28], ex_jidx, 2'b00} :
                               ex_pc + 32'd4 + {ex_immext[29:0], 2'b00};
  // movz / movn only write when the condition on rt holds
  assign ex_wen = ex_valid && ex_regwrite && (!ex_movz || ex_breg == 32'd0) && (!ex_movn || ex_breg != 32'd0);

  // store lane steering (little-endian)
  logic [3:0]  ex_be;
  logic [31:0] ex_wdata;
  always_comb begin
    case (ex_msize)
      2'd0:    begin ex_be = 4'b0001 << ex_result[1:0]; ex_wdata = {4{ex_breg[7:0]}}; end
      2'd1:    begin ex_be = ex_result[1] ? 4'b1100 : 4'b0011; ex_wdata = {2{ex_breg[15:0]}}; end
      default: begin ex_be = 4'b1111; ex_wdata = ex_breg; end
    endcase
  end

  logic ex_is_mmio, ex_dmem_we;
  assign ex_is_mmio = ex_result[31:16] == 16'hFFFF;
  assign ex_dmem_we = ex_valid && ex_memwrite && !ex_is_mmio;
  logic [DW-1:0] ex_daddr;
  assign ex_daddr = ex_result[DW+1:2];

  // ---------------- MEM / output
  logic mem_halt, uart_status;
  assign mem_halt    = mem_valid && mem_mmio_wr && mem_alu[4:2] == 3'd2;
  assign out_valid   = mem_valid && mem_mmio_wr && !halted;
  assign out_kind    = mem_alu[4:2];
  assign out_data    = mem_storeval;
  // a UART write sitting in MEM has not reached the transmitter yet: report busy already
  assign uart_status = uart_busy || (mem_valid && mem_mmio_wr && mem_alu[4:2] == 3'd4);

  // load lane extraction (little-endian)
  logic [31:0] mem_word, mem_load;
  logic [7:0]  mem_byte;
  logic [15:0] mem_half;
  assign mem_word = mem_mmio_rd ? mem_iordata : mem_rdata;
  assign mem_byte = mem_word[{mem_alu[1:0], 3'b000} +: 8];
  assign mem_half = mem_alu[1] ? mem_word[31:16] : mem_word[15:0];
  always_comb begin
    case (mem_msize)
      2'd0:    mem_load = {{24{!mem_lu && mem_byte[7]}}, mem_byte};
      2'd1:    mem_load = {{16{!mem_lu && mem_half[15]}}, mem_half};
      default: mem_load = mem_word;
    endcase
  end

  // ---------------- data memory (byte enables, synchronous read)
  logic advance;
  assign advance = !rst && !halted && !mem_halt;
  always_ff @(posedge clk) begin
    if (advance) begin
      if (ex_dmem_we && ex_be[0]) dmem[ex_daddr][7:0]   <= ex_wdata[7:0];
      if (ex_dmem_we && ex_be[1]) dmem[ex_daddr][15:8]  <= ex_wdata[15:8];
      if (ex_dmem_we && ex_be[2]) dmem[ex_daddr][23:16] <= ex_wdata[23:16];
      if (ex_dmem_we && ex_be[3]) dmem[ex_daddr][31:24] <= ex_wdata[31:24];
      mem_rdata <= dmem[ex_daddr];
    end
  end

  // ---------------- HI/LO and divider
  logic [33:0] div_trial;
  assign div_trial = {1'b0, div_r, div_q[31]} - {2'b00, div_d};
  always_ff @(posedge clk) begin
    if (rst) begin
      div_busy <= 1'b0; div_cnt <= 6'd0;
    end else if (div_busy) begin
      if (div_cnt != 6'd0) begin       // restoring division, one quotient bit per cycle
        if (!div_trial[33]) begin div_r <= div_trial[31:0]; div_q <= {div_q[30:0], 1'b1}; end
        else begin div_r <= {div_r[30:0], div_q[31]}; div_q <= {div_q[30:0], 1'b0}; end
        div_cnt <= div_cnt - 6'd1;
      end else begin
        lo <= div_negq ? -div_q : div_q;
        hi <= div_negr ? -div_r : div_r;
        div_busy <= 1'b0;
      end
    end else if (advance && ex_valid) begin
      case (ex_hilo)
        H_MULT, H_MULTU: {hi, lo} <= prod;
        H_MADD, H_MADDU: {hi, lo} <= {hi, lo} + prod;
        H_MSUB, H_MSUBU: {hi, lo} <= {hi, lo} - prod;
        H_MTHI: hi <= ex_a;
        H_MTLO: lo <= ex_a;
        H_DIV, H_DIVU: begin
          div_busy <= 1'b1; div_cnt <= 6'd32; div_r <= 32'd0;
          div_q <= (ex_hilo == H_DIV && ex_a[31]) ? -ex_a : ex_a;
          div_d <= (ex_hilo == H_DIV && ex_breg[31]) ? -ex_breg : ex_breg;
          div_negq <= ex_hilo == H_DIV && (ex_a[31] ^ ex_breg[31]);
          div_negr <= ex_hilo == H_DIV && ex_a[31];
        end
        default: ;
      endcase
    end
  end

  // ---------------- pipeline registers
  always_ff @(posedge clk) begin
    if (rst) begin
      pc <= 32'd0; id_valid <= 1'b0; ex_valid <= 1'b0; mem_valid <= 1'b0;
      mem_regwrite <= 1'b0; mem_memread <= 1'b0; mem_mmio_wr <= 1'b0; mem_mmio_rd <= 1'b0;
      wb_regwrite <= 1'b0; wb_memread <= 1'b0;
      halted <= 1'b0; instret <= 32'd0;
    end else if (advance) begin
      // IF -> ID (synchronous instruction memory read). A taken branch in EX squashes only the
      // instruction being fetched now (pc = branch+8); its delay slot is in ID and proceeds normally.
      if (!stall) begin
        id_pc <= pc; id_instr <= imem[pc[IW+1:2]]; id_valid <= !ex_taken;
        pc <= ex_taken ? ex_target : pc + 32'd4;
      end else if (ex_taken) begin
        pc <= ex_target;               // delay slot is held in ID by a stall: just redirect the fetch
      end
      // ID -> EX
      ex_valid <= id_valid && !stall;
      ex_pc <= id_pc; ex_rs <= id_rs; ex_rt <= id_rt; ex_dst <= id_dst; ex_shamt <= id_shamt;
      ex_rsval <= id_rsval; ex_rtval <= id_rtval; ex_immext <= id_immext; ex_jidx <= id_instr[25:0];
      ex_aluop <= id_aluop; ex_imm <= id_imm; ex_regwrite <= id_regwrite; ex_memread <= id_memread;
      ex_memwrite <= id_memwrite; ex_lu <= id_lu; ex_msize <= id_msize; ex_br <= id_br; ex_jump <= id_jump;
      ex_jr <= id_jr; ex_link <= id_link; ex_shvar <= id_shvar; ex_movz <= id_movz; ex_movn <= id_movn;
      ex_clo <= id_clo; ex_mulu <= id_mulu; ex_hilo <= id_hilo;
      // EX -> MEM (data memory is accessed on this edge, see above)
      mem_valid <= ex_valid; mem_alu <= ex_result; mem_storeval <= ex_breg; mem_dst <= ex_dst;
      mem_regwrite <= ex_wen; mem_memread <= ex_valid && ex_memread;
      mem_msize <= ex_msize; mem_lu <= ex_lu;
      mem_mmio_wr <= ex_valid && ex_memwrite && ex_is_mmio;
      mem_mmio_rd <= ex_is_mmio;
      mem_iordata <= (ex_result[4:2] == 3'd5) ? {31'd0, uart_status} : 32'd0;
      // MEM -> WB
      wb_regwrite <= mem_valid && mem_regwrite; wb_memread <= mem_memread; wb_dst <= mem_dst;
      wb_alu <= mem_alu; wb_load <= mem_load;
      if (wb_regwrite && wb_dst != 5'd0) rf[wb_dst] <= wb_val;
      if (mem_valid) instret <= instret + 32'd1;
    end else if (mem_halt) begin
      halted <= 1'b1;
    end
  end
endmodule
