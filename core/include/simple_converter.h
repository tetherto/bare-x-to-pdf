#ifndef SIMPLE_CONVERTER_H
#define SIMPLE_CONVERTER_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
  SC_STATUS_OK = 0,
  SC_STATUS_ERROR = 1,
  SC_STATUS_PANIC = 2,
  SC_STATUS_INVALID = 3,
  SC_STATUS_LIMIT = 4,
  SC_STATUS_CANCELLED = 5,
};

typedef struct {
  uint8_t *data;
  size_t len;
} sc_buffer_t;

typedef struct sc_cancel_s sc_cancel_t;

int
sc_convert(
  const uint8_t *input,
  size_t input_len,
  const char *from,
  const char *to,
  const char *fonts_dir,
  const sc_cancel_t *cancel,
  sc_buffer_t *out,
  sc_buffer_t *error
);

void
sc_free(sc_buffer_t *buffer);

const sc_cancel_t *
sc_cancel_create(void);

void
sc_cancel_retain(const sc_cancel_t *cancel);

void
sc_cancel_release(const sc_cancel_t *cancel);

void
sc_cancel_request(const sc_cancel_t *cancel);

#ifdef __cplusplus
}
#endif

#endif
