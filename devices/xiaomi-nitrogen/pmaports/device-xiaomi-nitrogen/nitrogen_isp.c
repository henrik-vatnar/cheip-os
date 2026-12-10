// SPDX-License-Identifier: MIT
//
// The pixel work of cheip-camera: the Mi MAX 3 receiver gives raw Bayer data
// (10 bit, MIPI packed, GRBG) and nothing in Linux turns it into pictures, so
// it is done here on the CPU. No libc: the same file builds for the phone's
// musl and for a test on any computer.
#include <stdint.h>

#define LUT_MAX 4095

// Where pixel (y, x) of an h x w picture goes once turned (rot: quarter turns
// counter-clockwise, 1 or 3, as numpy's rot90) and optionally mirrored.
static inline int32_t place(int y, int x, int h, int w, int rot, int mirror)
{
	int row = rot == 1 ? w - 1 - x : x;
	int col = rot == 1 ? y : h - 1 - y;

	if (mirror)
		col = h - 1 - col;
	return (int32_t)(row * h + col) * 3;
}

// m: 3x3 colour matrix (white balance included) in 1/1024, from black-level
// subtracted input to the 0..4095 range of the gamma table
static inline void colour(const int32_t *m, const uint8_t *gamma, int r, int g,
			  int b, int shift, uint8_t *out)
{
	for (int i = 0; i < 3; i++, m += 3) {
		// fits in 32 bits: |m| adds up to 120000 at most, values to 8000
		int32_t v = (m[0] * r + m[1] * g + m[2] * b) >> shift;

		out[i] = gamma[v < 0 ? 0 : v > LUT_MAX ? LUT_MAX : v];
	}
}

// Live view: one RGB pixel for every 2x2 Bayer cell (half size each way).
// Rows y0 to y1 of the half size picture, so that several cores can share it
void isp_preview(const uint8_t *src, int stride, int w, int h, const int32_t *m,
		 const uint8_t *gamma, int black, int rot, int mirror,
		 uint8_t *out, int y0, int y1)
{
	int ow = w / 2, oh = h / 2;

	// in upright strips: turned, a strip fills a few short runs of memory
	// instead of touching a new place for every pixel
	for (int x0 = 0; x0 < ow; x0 += 32) {
		int x1 = x0 + 32 < ow ? x0 + 32 : ow;

		for (int y = y0; y < y1; y++) {
			const uint8_t *a = src + (int32_t)(2 * y) * stride + x0 / 2 * 5;
			const uint8_t *c = a + stride;

			// five bytes hold four pixels, that is two cells
			for (int x = x0; x < x1; x += 2, a += 5, c += 5) {
				for (int k = 0; k < 2; k++) {
					int p = 2 * k;
					int g1 = (a[p] << 2) | ((a[4] >> (2 * p)) & 3);
					int r = (a[p + 1] << 2) | ((a[4] >> (2 * p + 2)) & 3);
					int bl = (c[p] << 2) | ((c[4] >> (2 * p)) & 3);
					int g2 = (c[p + 1] << 2) | ((c[4] >> (2 * p + 2)) & 3);

					colour(m, gamma, r - black, ((g1 + g2) >> 1) - black,
					       bl - black, 10,
					       out + place(y, x + k, oh, ow, rot, mirror));
				}
			}
		}
	}
}

// 10 bit packed to one 16 bit word per pixel
void isp_unpack(const uint8_t *src, int stride, int w, int h, uint16_t *dst)
{
	for (int y = 0; y < h; y++) {
		const uint8_t *a = src + (int32_t)y * stride;

		for (int x = 0; x < w; x += 4, a += 5)
			for (int p = 0; p < 4; p++)
				*dst++ = (a[p] << 2) | ((a[4] >> (2 * p)) & 3);
	}
}

// Adds one more frame of a burst to sum, moved by (dx, dy) to lie on the
// first one (even numbers, so that colours stay in place). Where it differs a
// lot (something moved) the first frame's own pixel is counted instead, so
// there are no ghosts.
void isp_add(const uint16_t *ref, const uint16_t *frame, int w, int h, int dx,
	     int dy, uint16_t *sum)
{
	for (int y = 0; y < h; y++) {
		int sy = y + dy;

		for (int x = 0; x < w; x++, ref++, sum++) {
			int sx = x + dx, v = *ref;

			if (sy >= 0 && sy < h && sx >= 0 && sx < w) {
				int f = frame[(int32_t)sy * w + sx];
				int d = f > v ? f - v : v - f;

				if (d <= 24 + (v >> 3))
					v = f;
			}
			*sum = (uint16_t)(*sum + v);
		}
	}
}

// reflection that keeps the Bayer colour of the position (w, h even)
static inline int edge(int i, int n)
{
	return i < 0 ? -i : i >= n ? 2 * n - 2 - i : i;
}

// The photo, full size: sum holds n added frames. Demosaic after Malvar, He
// and Cutler (linear, sharper than bilinear), then colour, gamma and turning.
// Rows y0 to y1.
void isp_photo(const uint16_t *sum, int n, int w, int h, const int32_t *m,
	       const uint8_t *gamma, int black, int rot, uint8_t *out, int y0,
	       int y1)
{
	// values in quarters of a raw step, so that averaging is not lost
	int32_t scale = (4 << 16) / n;

	for (int y = y0; y < y1; y++) {
		const uint16_t *row[5];

		for (int k = 0; k < 5; k++)
			row[k] = sum + (int32_t)edge(y + k - 2, h) * w;
		for (int x = 0; x < w; x++) {
			int xx[5], p[5][5];

			for (int k = 0; k < 5; k++)
				xx[k] = edge(x + k - 2, w);
#define AT(j, i) ((int)(((uint32_t)row[j][xx[i]] * (uint32_t)scale) >> 16))
			p[2][2] = AT(2, 2);
			p[1][2] = AT(1, 2); p[3][2] = AT(3, 2);
			p[2][1] = AT(2, 1); p[2][3] = AT(2, 3);
			p[0][2] = AT(0, 2); p[4][2] = AT(4, 2);
			p[2][0] = AT(2, 0); p[2][4] = AT(2, 4);
			p[1][1] = AT(1, 1); p[1][3] = AT(1, 3);
			p[3][1] = AT(3, 1); p[3][3] = AT(3, 3);
#undef AT
			int c = p[2][2];
			int ns = p[1][2] + p[3][2], ew = p[2][1] + p[2][3];
			int ns2 = p[0][2] + p[4][2], ew2 = p[2][0] + p[2][4];
			int dg = p[1][1] + p[1][3] + p[3][1] + p[3][3];
			int r, g, b;

			// all filters scaled by 16
			if ((y & 1) == (x & 1)) {	// a green pixel
				int hor = (10 * c + 8 * ew - 2 * dg - 2 * ew2 + ns2) >> 4;
				int ver = (10 * c + 8 * ns - 2 * dg - 2 * ns2 + ew2) >> 4;

				g = c;
				r = (y & 1) ? ver : hor;	// even rows are G R
				b = (y & 1) ? hor : ver;
			} else {
				int other = (12 * c + 4 * dg - 3 * (ns2 + ew2)) >> 4;

				g = (8 * c + 4 * (ns + ew) - 2 * (ns2 + ew2)) >> 4;
				r = (y & 1) ? other : c;
				b = (y & 1) ? c : other;
			}
			colour(m, gamma, r - 4 * black, g - 4 * black, b - 4 * black,
			       12, out + place(y, x, h, w, rot, 0));
		}
	}
}
