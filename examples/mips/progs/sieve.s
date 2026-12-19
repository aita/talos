# sieve of Eratosthenes up to 3000: print the number of primes and the largest
        li   $s0, 0xFFFF0000
        li   $s1, 0x100            # flags base (word per number)
        li   $s2, 3000
        li   $t1, 2
        li   $t9, 1
init:   sll  $t3, $t1, 2
        addu $t3, $t3, $s1
        sw   $t9, 0($t3)
        addiu $t1, $t1, 1
        bne  $t1, $s2, init
        nop                        # delay slot
        li   $t1, 2
outer:  mul  $t2, $t1, $t1
        slt  $t8, $t2, $s2
        beq  $t8, $zero, count
        nop                        # delay slot
        sll  $t3, $t1, 2
        addu $t3, $t3, $s1
        lw   $t4, 0($t3)
        beq  $t4, $zero, nexti
        nop                        # delay slot
mark:   sll  $t3, $t2, 2
        addu $t3, $t3, $s1
        sw   $zero, 0($t3)
        addu $t2, $t2, $t1
        slt  $t8, $t2, $s2
        bne  $t8, $zero, mark
        nop                        # delay slot
nexti:  addiu $t1, $t1, 1
        b    outer
        nop                        # delay slot
count:  li   $t1, 2
        li   $v0, 0
        li   $v1, 0
cl:     sll  $t3, $t1, 2
        addu $t3, $t3, $s1
        lw   $t4, 0($t3)
        beq  $t4, $zero, cn
        nop                        # delay slot
        addiu $v0, $v0, 1
        move $v1, $t1
cn:     addiu $t1, $t1, 1
        bne  $t1, $s2, cl
        nop                        # delay slot
        sw   $v0, 0($s0)
        sw   $v1, 0($s0)
        sw   $zero, 8($s0)
