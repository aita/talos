# recursive fib(n) for n = 0..20 (exercises jal/jr, the stack, load-use stalls)
        li   $s0, 0xFFFF0000
        li   $sp, 0x4000
        li   $s1, 0
        li   $s2, 21
next:   move $a0, $s1
        jal  fib
        nop                        # delay slot
        sw   $v0, 0($s0)
        addiu $s1, $s1, 1
        bne  $s1, $s2, next
        nop                        # delay slot
        sw   $zero, 8($s0)
fib:    slti $t0, $a0, 2
        beq  $t0, $zero, rec
        move $v0, $a0              # delay slot (harmless on the taken path)
        jr   $ra
        nop                        # delay slot
rec:    addiu $sp, $sp, -12
        sw   $ra, 8($sp)
        sw   $a0, 4($sp)
        addiu $a0, $a0, -1
        jal  fib
        nop                        # delay slot
        sw   $v0, 0($sp)
        lw   $a0, 4($sp)
        addiu $a0, $a0, -2
        jal  fib
        nop                        # delay slot
        lw   $t1, 0($sp)
        addu $v0, $v0, $t1
        lw   $ra, 8($sp)
        jr   $ra
        addiu $sp, $sp, 12         # delay slot: pops the frame
