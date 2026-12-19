/* DPI functions called from compiled processes */
#ifdef __cplusplus
extern "C" {
#endif
int c_mix(int a, int b) { return a * 3 + b; }
long long c_wide(long long a, char k) { return a * 31 + k; }
double c_half(double x) { return x / 2; }
#ifdef __cplusplus
}
#endif
