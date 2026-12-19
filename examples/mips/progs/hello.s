# print a string, then 1..10 summed, then halt
        li   $s0, 0xFFFF0000
        la   $t0, msg_end            # string is encoded inline as immediates
        li   $a0, 72
        sw   $a0, 4($s0)
        li   $a0, 105
        sw   $a0, 4($s0)
        li   $a0, 10
        sw   $a0, 4($s0)
        li   $t0, 0
        li   $t1, 1
        li   $t2, 11
loop:   addu $t0, $t0, $t1
        addiu $t1, $t1, 1
        bne  $t1, $t2, loop
        nop                        # delay slot
        sw   $t0, 0($s0)
        subu $t3, $zero, $t0         # negative number
        sw   $t3, 0($s0)
msg_end:
        sw   $zero, 8($s0)
