/* Harvard layout for the Talos MIPS example core (little-endian, mipsel).
   imem: code at address 0. dmem: rodata/data/bss/stack at 0x10000000 (the core decodes dmem from the
   low address bits only, so the base just has to be a multiple of the dmem size). Both memories are
   preloaded from hex images (mkhex.py), so .data needs no copy loop; crt0 only clears .bss. */
ENTRY(_start)
MEMORY {
  IMEM (rx)  : ORIGIN = 0x00000000, LENGTH = 64K
  DMEM (rw)  : ORIGIN = 0x10000000, LENGTH = 64K
}
SECTIONS {
  .text : { KEEP(*(.text.start)) *(.text .text.*) } > IMEM
  .rodata : ALIGN(4) { *(.rodata .rodata.*) } > DMEM
  .data : ALIGN(4) { *(.data .data.* .sdata .sdata.*) } > DMEM
  .bss (NOLOAD) : ALIGN(4) {
    __bss_start = .;
    *(.bss .bss.* .sbss .sbss.* COMMON)
    . = ALIGN(4);
    __bss_end = .;
  } > DMEM
  __stack_top = ORIGIN(DMEM) + LENGTH(DMEM);
  /DISCARD/ : { *(.comment) *(.pdr) *(.gnu.attributes) *(.MIPS.options) }
}
