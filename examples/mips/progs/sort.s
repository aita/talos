# fill 200 words with an LCG (uses mul), bubble sort, print checksum and a few elements
        li   $s0, 0xFFFF0000
        li   $s1, 0x100            # array base
        li   $s2, 200              # n
        li   $t0, 12345            # seed
        li   $t5, 1103515245
        li   $t1, 0
fill:   mul  $t0, $t0, $t5
        addiu $t0, $t0, 12345
        srl  $t2, $t0, 8
        andi $t2, $t2, 0xFFFF
        sll  $t3, $t1, 2
        addu $t3, $t3, $s1
        sw   $t2, 0($t3)
        addiu $t1, $t1, 1
        bne  $t1, $s2, fill
        nop                        # delay slot
        addiu $s3, $s2, -1         # outer: i = n-1 downto 1
outer:  li   $t1, 0
        move $t4, $s1
inner:  lw   $t6, 0($t4)
        lw   $t7, 4($t4)
        slt  $t8, $t7, $t6
        beq  $t8, $zero, noswap
        nop                        # delay slot
        sw   $t7, 0($t4)
        sw   $t6, 4($t4)
noswap: addiu $t4, $t4, 4
        addiu $t1, $t1, 1
        bne  $t1, $s3, inner
        nop                        # delay slot
        addiu $s3, $s3, -1
        bne  $s3, $zero, outer
        nop                        # delay slot
        li   $t1, 0                # checksum = sum(a[i] * (i+1)), check sortedness
        li   $v0, 0
        li   $v1, 1
        move $t4, $s1
sum:    lw   $t6, 0($t4)
        addiu $t1, $t1, 1
        mul  $t7, $t6, $t1
        addu $v0, $v0, $t7
        beq  $t1, $s2, done
        nop                        # delay slot
        lw   $t7, 4($t4)
        slt  $t8, $t7, $t6
        beq  $t8, $zero, ok
        nop                        # delay slot
        li   $v1, 0
ok:     addiu $t4, $t4, 4
        b    sum
        nop                        # delay slot
done:   sw   $v0, 0($s0)
        sw   $v1, 0($s0)
        lw   $t6, 0($s1)
        sw   $t6, 0($s0)
        lw   $t6, 796($s1)
        sw   $t6, 0($s0)
        sw   $zero, 8($s0)
