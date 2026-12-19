/*
 * veriuser.h - talos does not provide the PLI 1.0 routines (tf_* and the
 * acc_* routines of acc_user.h, deprecated since IEEE 1364-2005); this
 * header exists for VPI and DPI-C code that includes it without using them
 * (such as UVM's DPI code). Use the VPI (vpi_user.h) instead.
 */
#ifndef VERIUSER_H
#define VERIUSER_H

#include "vpi_user.h"

#endif /* VERIUSER_H */
