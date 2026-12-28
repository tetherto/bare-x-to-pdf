#include <assert.h>
#include <bare/module.h>
#include <js.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <utf.h>

#ifndef __wasm__
#include <uv.h>
#endif

#include "simple_converter.h"

typedef struct {
  const uint8_t *input;
  size_t input_len;
  char *from;
  char *to;
  char *fonts_dir;
  sc_buffer_t out;
  sc_buffer_t error;
  int status;
} simple_converter_job_t;

typedef struct {
  sc_job_t *job;
  bool busy;
  bool released;
} simple_converter_handle_t;

static const js_type_tag_t simple_converter__handle_tag = {0x8f3c2a51d4e6b709, 0x1b7e9d04c2a35f68};

// WebAssembly addons are single threaded and have no event loop, so they
// export only the synchronous calls and leave running them off the JavaScript
// thread to the embedder.
#ifndef __wasm__
typedef struct {
  uv_work_t work;
  js_env_t *env;
  js_deferred_t *deferred;
  js_deferred_teardown_t *teardown;
  js_ref_t *ref;
  bool exiting;
  simple_converter_handle_t *handle;
  int status;
  sc_buffer_t out;
  sc_buffer_t error;
} simple_converter_step_t;
#endif

static bool
simple_converter__string(js_env_t *env, js_value_t *value, char **result) {
  int err;

  bool is_string;
  err = js_is_string(env, value, &is_string);
  if (err != 0 || !is_string) return false;

  size_t len = 0;
  err = js_get_value_string_utf8(env, value, NULL, 0, &len);
  if (err != 0) return false;

  char *str = malloc(len + 1);
  if (str == NULL) return false;

  err = js_get_value_string_utf8(env, value, (utf8_t *) str, len + 1, &len);
  if (err != 0) {
    free(str);
    return false;
  }

  str[len] = '\0';

  if (strlen(str) != len) {
    free(str);
    return false;
  }

  *result = str;
  return true;
}

static void
simple_converter__job_release(simple_converter_job_t *job) {
  free(job->from);
  free(job->to);
  free(job->fonts_dir);
  sc_free(&job->out);
  sc_free(&job->error);
}

static bool
simple_converter__input(js_env_t *env, js_value_t *value, simple_converter_job_t *job) {
  int err;

  bool is_typedarray;
  err = js_is_typedarray(env, value, &is_typedarray);
  assert(err == 0);

  js_typedarray_type_t type = js_int8array;
  uint8_t *input = NULL;
  size_t input_len = 0;
  if (is_typedarray) {
    err = js_get_typedarray_info(env, value, &type, (void **) &input, &input_len, NULL, NULL);
  }
  if (!is_typedarray || err != 0 || type != js_uint8array) {
    err = js_throw_error(env, NULL, "input must be a Uint8Array");
    assert(err == 0);
    return false;
  }

  job->input = input;
  job->input_len = input_len;

  return true;
}

static bool
simple_converter__job_init(js_env_t *env, js_callback_info_t *info, simple_converter_job_t *job) {
  int err;

  memset(job, 0, sizeof(*job));

  size_t argc = 4;
  js_value_t *argv[4];

  err = js_get_callback_info(env, info, &argc, argv, NULL, NULL);
  assert(err == 0);

  if (argc < 4) {
    err = js_throw_error(env, NULL, "convert expects (bytes, from, to, fontsDir)");
    assert(err == 0);
    return false;
  }

  if (!simple_converter__input(env, argv[0], job)) return false;

  bool ok = simple_converter__string(env, argv[1], &job->from) &&
            simple_converter__string(env, argv[2], &job->to) &&
            simple_converter__string(env, argv[3], &job->fonts_dir);

  if (!ok) {
    simple_converter__job_release(job);
    err = js_throw_error(env, NULL, "from, to and fontsDir must be strings without NUL characters");
    assert(err == 0);
    return false;
  }

  return true;
}

static bool
simple_converter__preview_init(js_env_t *env, js_callback_info_t *info, simple_converter_job_t *job, uint32_t *page, double *scale, uint32_t *format) {
  int err;

  memset(job, 0, sizeof(*job));

  size_t argc = 6;
  js_value_t *argv[6];

  err = js_get_callback_info(env, info, &argc, argv, NULL, NULL);
  assert(err == 0);

  if (argc < 6) {
    err = js_throw_error(env, NULL, "preview expects (bytes, from, fontsDir, page, scale, format)");
    assert(err == 0);
    return false;
  }

  if (!simple_converter__input(env, argv[0], job)) return false;

  bool is_page, is_scale, is_format;
  err = js_is_number(env, argv[3], &is_page);
  assert(err == 0);
  err = js_is_number(env, argv[4], &is_scale);
  assert(err == 0);
  err = js_is_number(env, argv[5], &is_format);
  assert(err == 0);

  if (!is_page || !is_scale || !is_format) {
    err = js_throw_error(env, NULL, "page, scale and format must be numbers");
    assert(err == 0);
    return false;
  }

  err = js_get_value_uint32(env, argv[3], page);
  assert(err == 0);
  err = js_get_value_double(env, argv[4], scale);
  assert(err == 0);
  err = js_get_value_uint32(env, argv[5], format);
  assert(err == 0);

  bool ok = simple_converter__string(env, argv[1], &job->from) &&
            simple_converter__string(env, argv[2], &job->fonts_dir);

  if (!ok) {
    simple_converter__job_release(job);
    err = js_throw_error(env, NULL, "from and fontsDir must be strings without NUL characters");
    assert(err == 0);
    return false;
  }

  return true;
}

static void
simple_converter__run(simple_converter_job_t *job) {
  job->status = sc_convert(job->input, job->input_len, job->from, job->to, job->fonts_dir, &job->out, &job->error);
}

static void
simple_converter__finalize_output(js_env_t *env, void *data, void *finalize_hint) {
  sc_buffer_t *buffer = finalize_hint;
  sc_free(buffer);
  free(buffer);
}

static js_value_t *
simple_converter__output(js_env_t *env, sc_buffer_t *out) {
  int err;

  js_value_t *result;

  sc_buffer_t *owned = out->len > 0 ? malloc(sizeof(sc_buffer_t)) : NULL;

  if (owned != NULL) {
    *owned = *out;
    err = js_create_external_arraybuffer(env, owned->data, owned->len, simple_converter__finalize_output, owned, &result);
    if (err == 0) {
      out->data = NULL;
      out->len = 0;
      return result;
    }
    free(owned);
  }

  void *data;
  err = js_create_arraybuffer(env, out->len, &data, &result);
  assert(err == 0);

  if (out->len > 0) memcpy(data, out->data, out->len);

  return result;
}

static js_value_t *
simple_converter__error(js_env_t *env, int status, sc_buffer_t *error) {
  int err;

  js_value_t *message;
  if (error->len > 0) {
    err = js_create_string_utf8(env, (utf8_t *) error->data, error->len, &message);
  } else {
    err = js_create_string_utf8(env, (utf8_t *) "conversion failed", (size_t) -1, &message);
  }
  assert(err == 0);

  js_value_t *code = NULL;
  if (status == SC_STATUS_LIMIT) {
    err = js_create_string_utf8(env, (utf8_t *) "LIMIT", (size_t) -1, &code);
    assert(err == 0);
  }

  js_value_t *result;
  err = js_create_error(env, code, message, &result);
  assert(err == 0);

  return result;
}

static js_value_t *
simple_converter_convert_sync(js_env_t *env, js_callback_info_t *info) {
  int err;

  simple_converter_job_t job;
  if (!simple_converter__job_init(env, info, &job)) return NULL;

  simple_converter__run(&job);

  js_value_t *result = NULL;

  if (job.status == 0) {
    result = simple_converter__output(env, &job.out);
  } else {
    err = js_throw(env, simple_converter__error(env, job.status, &job.error));
    assert(err == 0);
  }

  simple_converter__job_release(&job);

  return result;
}

static void
simple_converter__finalize_handle(js_env_t *env, void *data, void *finalize_hint) {
  simple_converter_handle_t *handle = data;

  sc_job_free(handle->job);
  free(handle);
}

static void
simple_converter__free_job(simple_converter_handle_t *handle) {
  sc_job_free(handle->job);
  handle->job = NULL;
}

static js_value_t *
simple_converter__create(js_env_t *env, simple_converter_job_t *args, const uint32_t *page, double scale, uint32_t format) {
  int err;

  js_value_t *result = NULL;

  simple_converter_handle_t *handle = calloc(1, sizeof(simple_converter_handle_t));
  if (handle == NULL) {
    err = js_throw_error(env, NULL, "out of memory");
    assert(err == 0);
  } else {
    int status;
    if (page == NULL) {
      status = sc_job_create(args->input, args->input_len, args->from, args->to, args->fonts_dir, &handle->job, &args->error);
    } else {
      status = sc_preview_job_create(args->input, args->input_len, args->from, args->fonts_dir, *page, scale, format, &handle->job, &args->error);
    }

    if (status == SC_STATUS_OK) {
      err = js_create_object(env, &result);
      assert(err == 0);

      err = js_wrap(env, result, handle, simple_converter__finalize_handle, NULL, NULL);
      assert(err == 0);

      err = js_add_type_tag(env, result, &simple_converter__handle_tag);
      assert(err == 0);
    } else {
      free(handle);

      err = js_throw(env, simple_converter__error(env, status, &args->error));
      assert(err == 0);
    }
  }

  simple_converter__job_release(args);

  return result;
}

static js_value_t *
simple_converter_create_job(js_env_t *env, js_callback_info_t *info) {
  simple_converter_job_t args;
  if (!simple_converter__job_init(env, info, &args)) return NULL;

  return simple_converter__create(env, &args, NULL, 0, 0);
}

static js_value_t *
simple_converter_create_preview_job(js_env_t *env, js_callback_info_t *info) {
  simple_converter_job_t args;
  uint32_t page;
  double scale;
  uint32_t format;
  if (!simple_converter__preview_init(env, info, &args, &page, &scale, &format)) return NULL;

  return simple_converter__create(env, &args, &page, scale, format);
}

static simple_converter_handle_t *
simple_converter__handle(js_env_t *env, js_callback_info_t *info, js_value_t **value) {
  int err;

  size_t argc = 1;
  js_value_t *argv[1];

  err = js_get_callback_info(env, info, &argc, argv, NULL, NULL);
  assert(err == 0);

  bool is_handle = false;
  if (argc > 0) {
    bool is_object;
    err = js_is_object(env, argv[0], &is_object);
    assert(err == 0);

    if (is_object) {
      err = js_check_type_tag(env, argv[0], &simple_converter__handle_tag, &is_handle);
      assert(err == 0);
    }
  }

  if (!is_handle) {
    err = js_throw_type_error(env, NULL, "expected a job from createJob()");
    assert(err == 0);
    return NULL;
  }

  void *handle;
  err = js_unwrap(env, argv[0], &handle);
  assert(err == 0);

  if (value != NULL) *value = argv[0];

  return handle;
}

static simple_converter_handle_t *
simple_converter__steppable(js_env_t *env, js_callback_info_t *info, js_value_t **value) {
  int err;

  simple_converter_handle_t *handle = simple_converter__handle(env, info, value);
  if (handle == NULL) return NULL;

  if (handle->busy) {
    err = js_throw_error(env, NULL, "the job is already running a step");
    assert(err == 0);
    return NULL;
  }

  if (handle->job == NULL) {
    err = js_throw_error(env, NULL, "the job has been released");
    assert(err == 0);
    return NULL;
  }

  return handle;
}

static js_value_t *
simple_converter__step_result(js_env_t *env, int status, sc_buffer_t *out, sc_buffer_t *error, bool *failed) {
  int err;

  js_value_t *result;

  *failed = false;

  if (status == SC_STATUS_OK) {
    result = simple_converter__output(env, out);
  } else if (status == SC_STATUS_PENDING) {
    err = js_get_null(env, &result);
    assert(err == 0);
  } else {
    *failed = true;
    result = simple_converter__error(env, status, error);
  }

  return result;
}

static js_value_t *
simple_converter_step_job_sync(js_env_t *env, js_callback_info_t *info) {
  int err;

  simple_converter_handle_t *handle = simple_converter__steppable(env, info, NULL);
  if (handle == NULL) return NULL;

  sc_buffer_t out = {NULL, 0};
  sc_buffer_t error = {NULL, 0};

  int status = sc_job_step(handle->job, &out, &error);

  bool failed;
  js_value_t *result = simple_converter__step_result(env, status, &out, &error, &failed);

  sc_free(&out);
  sc_free(&error);

  if (failed) {
    err = js_throw(env, result);
    assert(err == 0);
    return NULL;
  }

  return result;
}

static js_value_t *
simple_converter_release_job(js_env_t *env, js_callback_info_t *info) {
  simple_converter_handle_t *handle = simple_converter__handle(env, info, NULL);
  if (handle == NULL) return NULL;

  handle->released = true;

  if (!handle->busy) simple_converter__free_job(handle);

  return NULL;
}

#ifndef __wasm__
static void
simple_converter__on_step(uv_work_t *work) {
  simple_converter_step_t *req = (simple_converter_step_t *) work;

  req->status = sc_job_step(req->handle->job, &req->out, &req->error);
}

static void
simple_converter__on_after_step(uv_work_t *work, int status) {
  int err;

  simple_converter_step_t *req = (simple_converter_step_t *) work;

  js_env_t *env = req->env;
  simple_converter_handle_t *handle = req->handle;

  handle->busy = false;

  if (handle->released || req->exiting) simple_converter__free_job(handle);

  if (!req->exiting) {
    js_handle_scope_t *scope;
    err = js_open_handle_scope(env, &scope);
    assert(err == 0);

    bool failed;
    js_value_t *result = simple_converter__step_result(env, status == 0 ? req->status : SC_STATUS_ERROR, &req->out, &req->error, &failed);

    if (failed) {
      err = js_reject_deferred(env, req->deferred, result);
    } else {
      err = js_resolve_deferred(env, req->deferred, result);
    }
    assert(err == 0);

    err = js_close_handle_scope(env, scope);
    assert(err == 0);

    err = js_delete_reference(env, req->ref);
    assert(err == 0);
  }

  err = js_finish_deferred_teardown_callback(req->teardown);
  assert(err == 0);

  sc_free(&req->out);
  sc_free(&req->error);
  free(req);
}

static void
simple_converter__on_step_teardown(js_deferred_teardown_t *teardown, void *data) {
  simple_converter_step_t *req = data;

  req->exiting = true;

  uv_cancel((uv_req_t *) &req->work);
}

static js_value_t *
simple_converter_step_job(js_env_t *env, js_callback_info_t *info) {
  int err;

  js_value_t *value;
  simple_converter_handle_t *handle = simple_converter__steppable(env, info, &value);
  if (handle == NULL) return NULL;

  simple_converter_step_t *req = calloc(1, sizeof(simple_converter_step_t));
  if (req == NULL) {
    err = js_throw_error(env, NULL, "out of memory");
    assert(err == 0);
    return NULL;
  }

  req->env = env;
  req->handle = handle;
  req->status = SC_STATUS_ERROR;

  err = js_create_reference(env, value, 1, &req->ref);
  assert(err == 0);

  js_value_t *promise;
  err = js_create_promise(env, &req->deferred, &promise);
  assert(err == 0);

  uv_loop_t *loop;
  err = js_get_env_loop(env, &loop);
  assert(err == 0);

  handle->busy = true;

  err = uv_queue_work(loop, &req->work, simple_converter__on_step, simple_converter__on_after_step);
  assert(err == 0);

  err = js_add_deferred_teardown_callback(env, simple_converter__on_step_teardown, req, &req->teardown);
  assert(err == 0);

  return promise;
}
#endif

static js_value_t *
simple_converter_exports(js_env_t *env, js_value_t *exports) {
  int err;

#define V(name, fn) \
  { \
    js_value_t *val; \
    err = js_create_function(env, name, -1, fn, NULL, &val); \
    assert(err == 0); \
    err = js_set_named_property(env, exports, name, val); \
    assert(err == 0); \
  }

  V("convertSync", simple_converter_convert_sync)
  V("createJob", simple_converter_create_job)
  V("createPreviewJob", simple_converter_create_preview_job)
#ifndef __wasm__
  V("stepJob", simple_converter_step_job)
#endif
  V("stepJobSync", simple_converter_step_job_sync)
  V("releaseJob", simple_converter_release_job)
#undef V

  return exports;
}

BARE_MODULE(simple_converter, simple_converter_exports)
