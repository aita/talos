# crt0 for the Talos MIPS example core: sp = top of dmem, clear .bss, call main(), then halt via MMIO.
        .set    noreorder
        .section .text.start, "ax"
        .globl  _start
        .ent    _start
_start:
        lui     $sp, %hi(__stack_top)
        addiu   $sp, $sp, %lo(__stack_top)
        lui     $t0, %hi(__bss_start)
        addiu   $t0, $t0, %lo(__bss_start)
        lui     $t1, %hi(__bss_end)
        addiu   $t1, $t1, %lo(__bss_end)
1:      beq     $t0, $t1, 2f
        nop
        sw      $zero, 0($t0)
        b       1b
        addiu   $t0, $t0, 4             # delay slot
2:      jal     main
        nop
        lui     $t0, 0xFFFF
        sw      $zero, 8($t0)           # halt
3:      b       3b
        nop
        .end    _start
