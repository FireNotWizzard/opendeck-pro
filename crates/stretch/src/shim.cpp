// Interface C minimale autour de Signalsmith Stretch, en stéréo planaire.
// Aucune exception ne doit traverser la frontière FFI : la création renvoie nullptr en cas d'échec.
#include <cmath>
#include <cstddef>
#include <new>
#include <vector>

#include "signalsmith-stretch.h"

struct odp_stretch {
    signalsmith::stretch::SignalsmithStretch<float> dsp{0x0d5ec};
};

extern "C" {

odp_stretch *odp_stretch_new(int block, int interval, int split) noexcept {
    try {
        auto *s = new odp_stretch;
        s->dsp.configure(2, block, interval, split != 0);
        // Premier passage à blanc : dimensionne tous les tampons internes maintenant,
        // pour que le thread audio n'alloue jamais ensuite.
        std::vector<float> silence(size_t(s->dsp.outputSeekLength(4.0f)) + 16, 1e-3f);
        std::vector<float> out(4096, 0.0f);
        const float *in[2] = {silence.data(), silence.data()};
        float *outs[2] = {out.data(), out.data()};
        s->dsp.outputSeek(in, s->dsp.outputSeekLength(4.0f));
        s->dsp.process(in, 1024, outs, 2048);
        s->dsp.reset();
        return s;
    } catch (...) {
        return nullptr;
    }
}

void odp_stretch_free(odp_stretch *s) noexcept { delete s; }
void odp_stretch_reset(odp_stretch *s) noexcept { s->dsp.reset(); }
int odp_stretch_input_latency(const odp_stretch *s) noexcept { return s->dsp.inputLatency(); }
int odp_stretch_output_latency(const odp_stretch *s) noexcept { return s->dsp.outputLatency(); }
int odp_stretch_seek_length(const odp_stretch *s, float rate) noexcept { return s->dsp.outputSeekLength(rate); }

void odp_stretch_transpose(odp_stretch *s, float factor, float tonality_limit) noexcept {
    s->dsp.setTransposeFactor(factor, tonality_limit);
}

void odp_stretch_formant(odp_stretch *s, float factor, int compensate) noexcept {
    s->dsp.setFormantFactor(factor, compensate != 0);
}

void odp_stretch_output_seek(odp_stretch *s, const float *l, const float *r, int len) noexcept {
    const float *in[2] = {l, r};
    s->dsp.outputSeek(in, len);
}

void odp_stretch_process(odp_stretch *s, const float *il, const float *ir, int in_len, float *ol, float *or_, int out_len) noexcept {
    const float *in[2] = {il, ir};
    float *out[2] = {ol, or_};
    s->dsp.process(in, in_len, out, out_len);
}
}
