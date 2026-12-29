/* First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
 * Historical STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8 rust/native_engine_bridge.c; reviewed V5 candidate. */
/* Narrow C ABI adapter for the EXACT reviewed llama/GGML build.
 * Build against the matching headers and libraries, never a guessed struct.
 * Rust owns scheduling, token generation loop, policy and lifetimes.
 * No Python, server, sockets, command execution or external downloads. */
#include "llama.h"
#include "ggml-backend.h"
#ifdef BC_ENABLE_CPU_MOE
#include "ggml-cpu.h"
#endif
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#define BC __declspec(dllexport)
#else
#define BC __attribute__((visibility("default")))
#endif
struct bc_engine { struct llama_model *model; struct llama_context *ctx; const struct llama_vocab *vocab; struct llama_context_params params; };
BC uint32_t bc_engine_abi(void) { return 5; }
/* Probe through the exact approved backend rather than summing OS VRAM.
   The same adapter owns the following open. A multi-device observation
   is ambiguous; return zero rather than inventing an aggregate budget. */
/* Static backend registration only. Never scan any directory for plugins. */
BC uint64_t bc_gpu_free(const char *folder) {
    if (!folder) return 0;
    size_t found = 0, free_bytes = 0;
    for (size_t i = 0; i < ggml_backend_dev_count(); ++i) {
        ggml_backend_dev_t d = ggml_backend_dev_get(i);
        if (!d) continue;
        if (ggml_backend_dev_type(d) == GGML_BACKEND_DEVICE_TYPE_GPU) {
            size_t available = 0, total = 0;
            ggml_backend_dev_memory(d, &available, &total);
            ++found;
            if (available <= total) free_bytes = available;
        }
    }
    return found == 1 ? (uint64_t)free_bytes : 0;
}
BC uint32_t bc_capabilities(void) {
    uint32_t caps = 2; /* Q4 option is compiled, not measured kernel support */
#ifdef BC_ENABLE_CPU_MOE
    caps |= 1;
#endif
    return caps;
}
static enum ggml_type bc_cache(uint32_t k) {
    return k == 0 ? GGML_TYPE_F16 : k == 1 ? GGML_TYPE_Q8_0 : GGML_TYPE_Q4_0;
}
BC void *bc_open(const char *folder, const char *model, uint32_t ctx, int32_t layers,
                 uint32_t k, uint32_t v, uint32_t mapping, bool kv_gpu, int32_t flash,
                 bool cpu_moe, uint32_t threads) {
    if (!folder || !model || ctx < 512 || ctx > 131072 || layers < -1 || layers > 65536 ||
        k > 2 || v > 2 || mapping > 1 || flash < -1 || flash > 1 || threads > 1024 ||
        (layers == 0 && (kv_gpu || cpu_moe)) || (v != 0 && flash == 0) ||
        ((k == 2 || v == 2) && flash != 1)) return NULL;
#ifndef BC_ENABLE_CPU_MOE
    if (cpu_moe) return NULL;
#endif
    /* Upstream llama_backend_init() scans for dynamic backends when its
       registry is empty. Static registration is lazy, so query the registry
       first and refuse an empty build rather than allowing plugin discovery.
       The CPU-only lane also requires a registered CPU device. The trusted
       host owns the exclusive process/session and exact static build. */
    if (ggml_backend_reg_count() == 0 ||
        (layers == 0 && !ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_CPU))) return NULL;
    struct bc_engine *e = calloc(1, sizeof(*e));
    if (!e) return NULL;
    llama_backend_init();
    struct llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = layers;
    mp.load_mode = mapping ? 1 : 0; /* exact reference ABI: mmap or read */
#ifdef BC_ENABLE_CPU_MOE
    /* Fixed expert-only pattern; no caller-controlled regex or pointer.
       Terminator required by the reviewed llama tensor override API. */
    struct llama_model_tensor_buft_override overrides[2] = {{0}};
    if (cpu_moe) {
        overrides[0].pattern = "\\.ffn_(up|down|gate|gate_up)_(ch|)exps";
        overrides[0].buft = ggml_backend_cpu_buffer_type();
        if (!overrides[0].buft) goto fail;
        mp.tensor_buft_overrides = overrides;
    }
#endif
    mp.check_tensors = true;
    e->model = llama_model_load_from_file(model, mp);
    if (!e->model) goto fail;
    e->vocab = llama_model_get_vocab(e->model);
    if (!e->vocab || llama_model_n_ctx_train(e->model) < ctx) goto fail;
    struct llama_context_params cp = llama_context_default_params();
    cp.n_ctx = ctx; cp.n_batch = ctx < 1024 ? ctx : 1024;
    cp.n_ubatch = cp.n_batch < 512 ? cp.n_batch : 512; cp.n_seq_max = 1;
    cp.offload_kqv = kv_gpu; cp.type_k = bc_cache(k); cp.type_v = bc_cache(v);
    cp.flash_attn_type = flash;
    if (threads) { cp.n_threads = (int32_t)threads; cp.n_threads_batch = (int32_t)threads; }
    cp.embeddings = false;
    e->params = cp;
    e->ctx = llama_init_from_model(e->model, cp);
    if (!e->ctx || !llama_get_memory(e->ctx)) goto fail;
    return e;
fail:
    if (e->ctx) llama_free(e->ctx);
    if (e->model) llama_model_free(e->model);
    llama_backend_free(); free(e); return NULL;
}
BC void bc_close(void *handle) {
    struct bc_engine *e = handle;
    if (!e) return;
    llama_free(e->ctx); llama_model_free(e->model); llama_backend_free(); free(e);
}
BC uint32_t bc_context(void *h) { return llama_n_ctx(((struct bc_engine *)h)->ctx); }
BC int32_t bc_template(void *h, const char *const *roles, const char *const *contents, size_t n, char *out, int32_t cap) {
    struct bc_engine *e=h;
    if (n == 0 || n > 32 || cap < 0) return -1;
    const char *tmpl = llama_model_chat_template(e->model, NULL);
    if (!tmpl || !*tmpl) return -1;
    struct llama_chat_message messages[32];
    for (size_t i=0;i<n;i++) { messages[i].role=roles[i]; messages[i].content=contents[i]; }
    return llama_chat_apply_template(tmpl,messages,n,true,out,cap);
}
BC int32_t bc_tokenize(void *h, const char *text, int32_t len, int32_t *out, int32_t cap) {
    return llama_tokenize(((struct bc_engine *)h)->vocab,text,len,out,cap,true,true);
}
BC void bc_clear(void *h) { llama_memory_clear(llama_get_memory(((struct bc_engine *)h)->ctx),true); }
BC bool bc_trim(void *h, int32_t keep) {
    return llama_memory_seq_rm(llama_get_memory(((struct bc_engine *)h)->ctx),0,keep,-1);
}
BC int32_t bc_pos_max(void *h) {
    return llama_memory_seq_pos_max(llama_get_memory(((struct bc_engine *)h)->ctx),0);
}
BC int32_t bc_decode(void *h, const int32_t *ids, int32_t n, int32_t pos, bool logits, bool (*cancel)(void *), void *data) {
    struct bc_engine *e=h;
    if (n<=0 || n>1024 || pos<0 || (uint64_t)pos+(uint64_t)n>llama_n_ctx(e->ctx) || (uint32_t)n>llama_n_batch(e->ctx)) return -1;
    struct llama_batch b=llama_batch_init(n,0,1);
    if (!b.token||!b.pos||!b.n_seq_id||!b.seq_id||!b.logits) { llama_batch_free(b); return -1; }
    for(int32_t i=0;i<n;i++) {
        if(!b.seq_id[i]) { llama_batch_free(b); return -1; }
        b.token[i]=ids[i]; b.pos[i]=pos+i; b.n_seq_id[i]=1; b.seq_id[i][0]=0; b.logits[i]=logits&&i==n-1;
    }
    b.n_tokens=n;
    llama_set_abort_callback(e->ctx,cancel,data);
    int32_t result=llama_decode(e->ctx,b);
    llama_set_abort_callback(e->ctx,NULL,NULL);
    llama_batch_free(b);
    return result;
}
BC void *bc_sampler(void) { return llama_sampler_init_greedy(); }
BC void bc_sampler_free(void *s) { llama_sampler_free(s); }
BC int32_t bc_sample(void *h, void *s) { return llama_sampler_sample(s,((struct bc_engine *)h)->ctx,-1); }
BC bool bc_eog(void *h, int32_t token) { return llama_vocab_is_eog(((struct bc_engine *)h)->vocab,token); }
BC int32_t bc_piece(void *h, int32_t token, char *out, int32_t cap) {
    return llama_token_to_piece(((struct bc_engine *)h)->vocab,token,out,cap,0,false);
}


/* Isolated embedding context: no shared generation KV fallback.
 * Exact header ABI is checked at build time, not guessed from ctypes.
 * Mean pooling + Rust L2 normalization, one bounded native batch. */
BC int32_t bc_embed(void *h, const char *text, int32_t len, float *out, int32_t cap,
                    bool (*cancel)(void *), void *data) {
    struct bc_engine *e=h;
    if (!e || !text || !out || len<=0 || len>65536 || cap<=0 || cap>8192 ||
        (cancel && cancel(data))) return -1;
    int32_t dim=llama_model_n_embd(e->model);
    if (dim<=0 || dim>cap) return -1;
    int32_t ids[1024];
    int32_t limit=(int32_t)e->params.n_batch;
    if (limit>1024) limit=1024;
    int32_t n=llama_tokenize(e->vocab,text,len,ids,limit,true,false);
    if (n<=0 || n>limit || (cancel && cancel(data))) return -1;
    struct llama_context_params cp=e->params;
    cp.embeddings=true;
    cp.pooling_type=LLAMA_POOLING_TYPE_MEAN;
    struct llama_context *ctx=llama_init_from_model(e->model,cp);
    if (!ctx) return -1;
    int32_t result=-1;
    if (llama_pooling_type(ctx)!=LLAMA_POOLING_TYPE_MEAN ||
        llama_n_ctx(ctx)<(uint32_t)n || llama_n_batch(ctx)<(uint32_t)n) goto finish;
    struct llama_batch b=llama_batch_init(n,0,1);
    if (!b.token || !b.pos || !b.n_seq_id || !b.seq_id || !b.logits) goto free_batch;
    for (int32_t i=0;i<n;i++) {
        if (!b.seq_id[i]) goto free_batch;
        b.token[i]=ids[i]; b.pos[i]=i; b.n_seq_id[i]=1; b.seq_id[i][0]=0; b.logits[i]=true;
    }
    b.n_tokens=n;
    llama_set_abort_callback(ctx,cancel,data);
    int32_t rc=llama_decode(ctx,b);
    llama_set_abort_callback(ctx,NULL,NULL);
    if (rc==0 && !(cancel && cancel(data))) {
        const float *vec=llama_get_embeddings_seq(ctx,0);
        if (vec) { memcpy(out,vec,(size_t)dim*sizeof(float)); result=dim; }
    }
free_batch:
    llama_batch_free(b);
finish:
    llama_free(ctx);
    return result;
}
