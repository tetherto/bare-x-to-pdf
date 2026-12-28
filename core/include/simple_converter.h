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
  SC_STATUS_PENDING = 5,
};

enum {
  SC_PREVIEW_PNG = 0,
  SC_PREVIEW_RGBA = 1,
};

typedef struct {
  uint8_t *data;
  size_t len;
} sc_buffer_t;

typedef struct sc_job_s sc_job_t;

int
sc_convert(
  const uint8_t *input,
  size_t input_len,
  const char *from,
  const char *to,
  const char *fonts_dir,
  sc_buffer_t *out,
  sc_buffer_t *error
);

int
sc_job_create(
  const uint8_t *input,
  size_t input_len,
  const char *from,
  const char *to,
  const char *fonts_dir,
  sc_job_t **job,
  sc_buffer_t *error
);

int
sc_preview_job_create(
  const uint8_t *input,
  size_t input_len,
  const char *from,
  const char *fonts_dir,
  uint32_t page,
  double scale,
  uint32_t format,
  sc_job_t **job,
  sc_buffer_t *error
);

int
sc_job_step(sc_job_t *job, sc_buffer_t *out, sc_buffer_t *error);

void
sc_job_free(sc_job_t *job);

void
sc_free(sc_buffer_t *buffer);

#ifdef __cplusplus
}
#endif

#endif
