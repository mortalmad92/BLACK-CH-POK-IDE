/* Narrow C ABI adapter for the EXACT reviewed llama/GGML build.
 * Build against the matching headers and libraries, never a guessed struct.
 * Rust owns scheduling, token generation loop, policy and lifetimes.
 * No Python, server, sockets, command execution or external downloads. */
#include "llama.h"
#include "ggml-backend.h"
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#define BC __declspec(dllexport)
#else
#define BC __attribute__((visibility("default")))
#endif
struct bc_engine { struct llama_model *model; struct llama_context *ctx; const struct llama_vocab *vocab; };
BC uint32_t bc_engine_abi(void) { return 2; }
BC void *bc_open(const char *folder, const char *model, uint32_t ctx, int32_t layers) {
    if (!folder || !model || ctx < 512 || ctx > 131072 || layers < -1 || layers > 65536) return NULL;
    struct bc_engine *e = calloc(1, sizeof(*e));
    if (!e) return NULL;
    ggml_backend_load_all_from_path(folder);
    llama_backend_init();
    struct llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = layers;
    mp.load_mode = 1; /* mmap: exact reference ABI */
    mp.check_tensors = true;
    e->model = llama_model_load_from_file(model, mp);
    if (!e->model) goto fail;
    e->vocab = llama_model_get_vocab(e->model);
    if (!e->vocab || llama_model_n_ctx_train(e->model) < ctx) goto fail;
    struct llama_context_params cp = llama_context_default_params();
    cp.n_ctx = ctx; cp.n_batch = ctx < 1024 ? ctx : 1024;
    cp.n_ubatch = cp.n_batch < 512 ? cp.n_batch : 512; cp.n_seq_max = 1;
    cp.offload_kqv = false; cp.type_k = GGML_TYPE_Q8_0; cp.type_v = GGML_TYPE_Q8_0;
    cp.embeddings = false;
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
