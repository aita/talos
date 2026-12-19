# exercises the newer instructions and their hazards; every result is printed as an int
# (checked against golden.py; the comments give the expected values)
        li   $s0, 0xFFFF0000
        li   $s1, 0x200              # scratch data area
# --- byte / halfword stores and loads (little-endian)
        li   $t0, 0x8899AABB
        sw   $t0, 0($s1)
        lb   $t1, 0($s1)             # 0xBB -> -69 (load-use right after)
        sw   $t1, 0($s0)
        lbu  $t1, 1($s1)             # 0xAA = 170
        sw   $t1, 0($s0)
        lh   $t1, 2($s1)             # 0x8899 -> -30567
        sw   $t1, 0($s0)
        lhu  $t1, 0($s1)             # 0xAABB = 43707
        sw   $t1, 0($s0)
        li   $t2, 0x11
        sb   $t2, 3($s1)
        li   $t2, 0x2233
        sh   $t2, 0($s1)
        lw   $t1, 0($s1)             # 0x11992233 = 295248435
        sw   $t1, 0($s0)
        sb   $t1, 5($s1)             # store-data from a load (load-use on rt)
        lbu  $t3, 5($s1)             # 0x33 = 51
        sw   $t3, 0($s0)
# --- variable shifts, nor, xori, slti/sltiu, lui
        li   $t0, -1024
        li   $t1, 36                 # shift amount uses only the low 5 bits (4)
        sllv $t2, $t0, $t1
        sw   $t2, 0($s0)             # -16384
        srlv $t2, $t0, $t1
        sw   $t2, 0($s0)             # 0x0FFFFFC0 = 268435392
        srav $t2, $t0, $t1
        sw   $t2, 0($s0)             # -64
        nor  $t2, $t0, $zero
        sw   $t2, 0($s0)             # 1023
        xori $t2, $t0, 0xFFFF
        sw   $t2, 0($s0)             # 0xFFFF03FF -> -64513
        slti $t2, $t0, -1000
        sw   $t2, 0($s0)             # 1
        sltiu $t2, $t0, 5
        sw   $t2, 0($s0)             # 0
        sltiu $t2, $zero, -1         # 0 < 0xFFFFFFFF unsigned
        sw   $t2, 0($s0)             # 1
        lui  $t2, 0x1234
        sw   $t2, 0($s0)             # 305397760
# --- movz / movn, clz / clo
        li   $t3, 77
        li   $t4, 5
        movz $t4, $t3, $zero         # taken: 77
        sw   $t4, 0($s0)
        movn $t4, $zero, $zero       # not taken: stays 77
        sw   $t4, 0($s0)
        movn $t4, $t1, $t3           # taken: 36
        sw   $t4, 0($s0)
        clz  $t5, $t3                # 25
        sw   $t5, 0($s0)
        clz  $t5, $zero              # 32
        sw   $t5, 0($s0)
        clo  $t5, $t0                # 22
        sw   $t5, 0($s0)
# --- mult / div and HI/LO hazards
        li   $t0, -7
        li   $t1, 3
        mult $t0, $t1
        mflo $t2                     # -21 (mflo straight after mult)
        sw   $t2, 0($s0)
        mfhi $t2                     # -1
        sw   $t2, 0($s0)
        li   $t3, 0x10000
        multu $t3, $t3
        mfhi $t2                     # 1
        sw   $t2, 0($s0)
        mflo $t2                     # 0
        sw   $t2, 0($s0)
        multu $t0, $t1               # 0xFFFFFFF9 * 3 = 0x2_FFFFFFEB
        mfhi $t2                     # 2
        sw   $t2, 0($s0)
        div  $t0, $t1
        mflo $t2                     # -2 (stalls on the running divide)
        sw   $t2, 0($s0)
        mfhi $t2                     # -1
        sw   $t2, 0($s0)
        divu $t0, $t1                # 4294967289 / 3
        mflo $t2                     # 1431655763
        sw   $t2, 0($s0)
        mfhi $t2                     # 0
        sw   $t2, 0($s0)
        li   $t5, 0x80000000
        li   $t6, -1
        div  $t5, $t6                # overflow case: lo = 0x80000000, hi = 0
        mflo $t2
        sw   $t2, 0($s0)             # -2147483648
        div  $t1, $zero              # divide by zero (implementation defined, see golden.py)
        mflo $t2
        sw   $t2, 0($s0)             # -1
        mfhi $t2
        sw   $t2, 0($s0)             # 3
        li   $t7, 100
        divu $t7, $t1
        addiu $t8, $t7, 1            # independent work overlaps the divide
        addiu $t8, $t8, 1
        mflo $t2
        addu $t2, $t2, $t8           # 33 + 102 = 135
        sw   $t2, 0($s0)
        mthi $t0
        mtlo $t1
        madd $t0, $t1                # {hi,lo} = {-7, 3} + (-21) -> hi -8, lo -18
        mflo $t2
        sw   $t2, 0($s0)             # -18
        mfhi $t2
        sw   $t2, 0($s0)             # -8
        msubu $t1, $t1               # -18 - 9 = -27
        mflo $t2
        sw   $t2, 0($s0)             # -27
        maddu $t5, $t1               # + 0x80000000*3 (unsigned) -> hi = -6, lo = 0x7FFFFFE5
        mfhi $t2
        sw   $t2, 0($s0)             # -6
        mflo $t2
        sw   $t2, 0($s0)             # 2147483621
        mul  $t2, $t0, $t1           # mul does not touch hi/lo
        mfhi $t3
        addu $t2, $t2, $t3           # -21 + (-6)
        sw   $t2, 0($s0)             # -27
# --- branches with delay slots
        li   $t0, -5
        li   $t2, 0
        bltz $t0, L1
        addiu $t2, $t2, 1            # delay slot always runs
        addiu $t2, $t2, 100          # skipped
L1:     bgez $t0, L2                 # not taken
        addiu $t2, $t2, 2
        addiu $t2, $t2, 10
L2:     blez $zero, L3
        addiu $t2, $t2, 4
        addiu $t2, $t2, 100
L3:     bgtz $zero, L4               # not taken
        nop
        addiu $t2, $t2, 20
L4:     sw   $t2, 0($s0)             # 1+2+10+4+20 = 37
        bal  L5
        nop
        addiu $t2, $zero, 1000       # executed after return
        b    L6
        nop
L5:     move $t3, $ra
        jr   $ra
        sw   $t3, 0($s0)             # delay slot prints the link address
L6:     sw   $t2, 0($s0)             # 1000
        la   $t4, sub1
        jalr $s7, $t4                # link into $s7
        nop
        sw   $v0, 0($s0)             # 42
        bltzal $t0, sub2             # taken, links
        nop
        bgezal $t0, sub2             # not taken, still links ($ra = pc+8)
        nop
        move $t9, $ra
        sw   $t9, 0($s0)
        sw   $v1, 0($s0)             # 7
# --- load-use into a branch, and a branch reading a just-computed value
        lw   $t1, 0($s1)
        bne  $t1, $zero, L7
        addiu $t1, $t1, 1
        sw   $zero, 0($s0)           # skipped
L7:     sw   $t1, 0($s0)             # 295248436
        sw   $zero, 8($s0)
sub1:   jr   $s7
        addiu $v0, $zero, 42
sub2:   jr   $ra
        addiu $v1, $zero, 7
