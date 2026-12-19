/*
 * vcsuser.h - an empty header for building UVM's DPI code (src/dpi/uvm_dpi.cc
 * of the UVM library) for talos. UVM selects its HDL backdoor code by
 * simulator; its VCS variant (-DVCS) uses only the standard VPI routines,
 * which talos provides, and includes this header:
 *
 *   c++ -shared -fPIC -DVCS -I<talos>/contrib/dpi $UVM_HOME/src/dpi/uvm_dpi.cc -o uvm_dpi.so
 *
 * (`talos run --uvm-dpi` does this by itself.)
 */
#ifndef TALOS_VCSUSER_H
#define TALOS_VCSUSER_H
#endif
