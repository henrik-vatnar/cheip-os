#include <atomic>
#include <algorithm>
#include <android/log.h>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <time.h>
#include <unistd.h>
#include "EaselManagerClient.h"
#include "HdrPlusClient.h"

namespace android { class ApEaselMetadataManager { public:
    static int convertAndReturnRequestMetadata(pbcamera::RequestMetadata*, const ::CameraMetadata&);
}; }
using namespace android;
using namespace pbcamera;
constexpr int W = 4032, H = 3024, OW = 1280, OH = 960;
constexpr uint32_t REQUEST = 7341;

static void check(const char *stage, int rc) {
    printf("%s: %d\n", stage, rc);
    if (rc != 0) _Exit(1);
}

class Listener final : public HdrPlusClientListener {
public:
    std::atomic<int> result{0};
    void onOpened(std::unique_ptr<HdrPlusClient>) override {}
    void onOpenFailed(status_t rc) override { printf("open failed %d\n", rc); result = -1; }
    void onFatalError() override { puts("fatal error"); result = -1; }
    void onCaptureResult(CaptureResult *r, const camera_metadata_t &) override {
        printf("capture result request=%u buffers=%zu\n", r->requestId, r->outputBuffers.size());
        if (r->requestId == REQUEST && r->outputBuffers.size() == 1 &&
            r->outputBuffers.front().streamId == 2) result = 1;
    }
    void onFailedCaptureResult(CaptureResult *) override { puts("failed capture"); result = -1; }
    void onShutter(uint32_t id, int64_t ns) override { printf("shutter %u %lld\n", id, (long long)ns); }
    void onNextCaptureReady(uint32_t) override {}
    void onPostview(uint32_t, std::unique_ptr<std::vector<uint8_t>>, uint32_t, uint32_t, uint32_t, int32_t) override {}
};

template <typename T> void put(CameraMetadata &m, uint32_t tag, std::initializer_list<T> values) {
    if (m.update(tag, values.begin(), values.size()) != 0) {
        printf("metadata rejected tag %#x\n", tag); exit(1);
    }
}

// Estimate one illuminant for the fixed-control burst. Sample complete RGGB
// cells on the sensor, before tone mapping, excluding shadows and clipping.
static bool estimateWhiteBalance(const std::vector<uint8_t> &raw, float &red, float &blue) {
    const int stride = W * 5 / 4;
    uint64_t rSum = 0, gSum = 0, bSum = 0;
    unsigned count = 0;
    for (int y = 0; y < H; y += 32) {
        for (int x = 0; x < W; x += 32) {
            const auto *top = &raw[y * stride + x / 4 * 5];
            const auto *bottom = top + stride;
            const int r = (top[0] << 2) | (top[4] & 3);
            const int gr = (top[1] << 2) | ((top[4] >> 2) & 3);
            const int gb = (bottom[0] << 2) | (bottom[4] & 3);
            const int b = (bottom[1] << 2) | ((bottom[4] >> 2) & 3);
            if (std::min({r, gr, gb, b}) < 72 || std::max({r, gr, gb, b}) > 960)
                continue;
            rSum += r - 64;
            gSum += gr + gb - 128;
            bSum += b - 64;
            ++count;
        }
    }
    if (count < 64) return false;
    red = std::clamp(float(gSum) / (2 * rSum), 0.5f, 4.0f);
    blue = std::clamp(float(gSum) / (2 * bSum), 0.5f, 4.0f);
    return true;
}

int main(int argc, char **) {
    __android_log_set_logger(__android_log_stderr_logger);
    __android_log_set_minimum_priority(ANDROID_LOG_VERBOSE);
    setvbuf(stdout, nullptr, _IONBF, 0);
    std::vector<uint8_t> raw(W*H*5/4), out(OW*OH*3/2, 0xa5);
    // The camera-side helper records one fixed-control burst and a timestamp
    // for every file. CAMSS timestamps the write-master done interrupt.
    FILE *burst = fopen("/run/burst/frames", "r");
    unsigned lines, gainCode, lineLength, pixelRate;
    if (!burst || fscanf(burst, "%u %u %u %u", &lines, &gainCode,
                         &lineLength, &pixelRate) != 4 ||
        !lines || lines > 65535 || gainCode > 896 || lineLength < W ||
        lineLength > 65535 || !pixelRate) return 1;
    const int64_t exposureNs = int64_t(lines) * lineLength * 1000000000 / pixelRate;
    const int64_t readoutNs = int64_t(3031) * lineLength * 1000000000 / pixelRate;
    const int iso = (100 * 1024 + (1024 - gainCode) / 2) / (1024 - gainCode);
    printf("burst exposure %lld ns, analogue gain 1024/(1024-%u), ISO %d\n",
           (long long)exposureNs, gainCode, iso);
    CameraMetadata request;
    put<int32_t>(request,ANDROID_SCALER_CROP_REGION,{0,0,W,H});
    put<int32_t>(request,ANDROID_CONTROL_AE_EXPOSURE_COMPENSATION,{0});
    RequestMetadata converted{};
    check("convert capture metadata", ApEaselMetadataManager::convertAndReturnRequestMetadata(&converted,request));
    if (argc > 1) return 0;
    auto manager = EaselManagerClient::create();
    if (!manager || !manager->isEaselPresentOnDevice()) { puts("manager reports Easel unavailable"); return 1; }
    check("manager open", manager->open());
    Listener listener;
    std::unique_ptr<HdrPlusClient> client;
    check("open HDR+ client", manager->openHdrPlusClient(&listener, &client));
    CameraMetadata stat;
    using R = camera_metadata_rational_t;
    const std::initializer_list<R> identity = {{1,1},{0,1},{0,1},{0,1},{1,1},{0,1},{0,1},{0,1},{1,1}};
    put<uint8_t>(stat,ANDROID_FLASH_INFO_AVAILABLE,{1});
    put<int32_t>(stat,ANDROID_SENSOR_INFO_SENSITIVITY_RANGE,{100,3200});
    put<int32_t>(stat,ANDROID_SENSOR_MAX_ANALOG_SENSITIVITY,{800});
    put<int32_t>(stat,ANDROID_SENSOR_INFO_PIXEL_ARRAY_SIZE,{W,H});
    put<int32_t>(stat,ANDROID_SENSOR_INFO_ACTIVE_ARRAY_SIZE,{0,0,W,H});
    put<int32_t>(stat,ANDROID_SCALER_AVAILABLE_STREAM_CONFIGURATIONS,{HAL_PIXEL_FORMAT_YCbCr_420_888,OW,OH,0});
    for (auto tag : {ANDROID_SENSOR_REFERENCE_ILLUMINANT1,ANDROID_SENSOR_REFERENCE_ILLUMINANT2})
        put<uint8_t>(stat,tag,{21});
    for (auto tag : {ANDROID_SENSOR_CALIBRATION_TRANSFORM1,ANDROID_SENSOR_CALIBRATION_TRANSFORM2,ANDROID_SENSOR_COLOR_TRANSFORM1,ANDROID_SENSOR_COLOR_TRANSFORM2})
        put(stat,tag,identity);
    put<int32_t>(stat,ANDROID_SENSOR_INFO_WHITE_LEVEL,{1023});
    put<uint8_t>(stat,ANDROID_SENSOR_INFO_COLOR_FILTER_ARRANGEMENT,{0});
    put<float>(stat,ANDROID_LENS_INFO_AVAILABLE_APERTURES,{1.8f});
    put<float>(stat,ANDROID_LENS_INFO_AVAILABLE_FOCAL_LENGTHS,{4.44f});
    put<int32_t>(stat,ANDROID_LENS_INFO_SHADING_MAP_SIZE,{2,2});
    put<uint8_t>(stat,ANDROID_LENS_INFO_FOCUS_DISTANCE_CALIBRATION,{1});
    put<int32_t>(stat,ANDROID_CONTROL_AE_COMPENSATION_RANGE,{-6,6});
    put<R>(stat,ANDROID_CONTROL_AE_COMPENSATION_STEP,{{1,3}});
    auto meta=stat.getAndLock(); check("static metadata",client->setStaticMetadata(*meta)); stat.unlock(meta);
    InputConfiguration ic;
    ic.isSensorInput = false;
    ic.sensorMode.timestampOffsetNs = ic.sensorMode.timestampCropOffsetNs = 0;
    ic.sensorMode.format = HAL_PIXEL_FORMAT_RAW10;
    auto &in=ic.streamConfig; in.id=1; in.image.width=W; in.image.height=H; in.image.format=HAL_PIXEL_FORMAT_RAW10;
    in.image.planes.resize(1); in.image.planes[0].stride=W*5/4; in.image.planes[0].scanline=H;
    StreamConfiguration oc; oc.id=2; oc.image.width=OW; oc.image.height=OH; oc.image.format=HAL_PIXEL_FORMAT_YCrCb_420_SP;
    oc.image.planes.resize(2); oc.image.planes[0].stride=oc.image.planes[1].stride=OW;
    oc.image.planes[0].scanline=OH; oc.image.planes[1].scanline=OH/2;
    check("configure AP RAW10 -> NV21",client->configureStreams(ic,{oc}));
    check("enable ZSL",client->setZslHdrPlusMode(true));
    StreamBuffer input{1,-1,raw.data(),static_cast<uint32_t>(raw.size())};
    CaptureRequest req; req.id=REQUEST; req.outputBuffers.push_back({2,-1,out.data(),static_cast<uint32_t>(out.size())});
    bool submitted=false;
    bool whiteBalanceReady = false;
    float redGain = 1.0f, blueGain = 1.0f;
    long long previous = 0;
    for (unsigned i=0;i<32 && !listener.result;++i) {
        unsigned seq;
        long long completed;
        if (fscanf(burst, "%u %lld", &seq, &completed) != 2) break;
        if (seq != i || completed <= previous) return 1;
        previous = completed;
        char path[96];
        snprintf(path, sizeof(path), "/run/burst/frame-cam0-stream0-%06u.raw", seq);
        FILE *f = fopen(path, "rb");
        // Center-crop four complete rows from each end; RGGB phase is unchanged.
        if (!f || fseek(f, 4*W*5/4, SEEK_SET) ||
            fread(raw.data(),1,raw.size(),f)!=raw.size() ||
            fseek(f, 4*W*5/4-1, SEEK_CUR) || fgetc(f)==EOF || fgetc(f)!=EOF) return 1;
        fclose(f);
        if (!whiteBalanceReady) {
            whiteBalanceReady = estimateWhiteBalance(raw, redGain, blueGain);
            if (whiteBalanceReady)
                printf("burst white balance R/G/B %.3f/1/%.3f\n", redGain, blueGain);
        }
        // Estimated end of first retained row's integration, from actual
        // frame completion and the mode's rolling readout interval.
        const int64_t ns = completed - readoutNs + int64_t(4)*lineLength*1000000000/pixelRate;
        CameraMetadata frame;
        put<int64_t>(frame,ANDROID_SENSOR_TIMESTAMP,{ns - exposureNs});
        put<int64_t>(frame,ANDROID_SENSOR_EXPOSURE_TIME,{exposureNs});
        put<int32_t>(frame,ANDROID_SENSOR_SENSITIVITY,{iso});
        put<int32_t>(frame,ANDROID_CONTROL_POST_RAW_SENSITIVITY_BOOST,{100});
        put<float>(frame,ANDROID_COLOR_CORRECTION_GAINS,{redGain,1,1,blueGain});
        put(frame,ANDROID_COLOR_CORRECTION_TRANSFORM,identity);
        put<R>(frame,ANDROID_SENSOR_NEUTRAL_COLOR_POINT,
               {{1024, int32_t(redGain*1024 + 0.5f)}, {1,1},
                {1024, int32_t(blueGain*1024 + 0.5f)}});
        put<double>(frame,ANDROID_SENSOR_NOISE_PROFILE,{0.001,0.0001,0.001,0.0001,0.001,0.0001,0.001,0.0001});
        put<float>(frame,ANDROID_SENSOR_DYNAMIC_BLACK_LEVEL,{64,64,64,64});
        put<float>(frame,ANDROID_STATISTICS_LENS_SHADING_MAP,{1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1});
        put<float>(frame,ANDROID_LENS_FOCUS_DISTANCE,{0}); put<int32_t>(frame,ANDROID_CONTROL_AE_EXPOSURE_COMPENSATION,{0});
        put<uint8_t>(frame,ANDROID_CONTROL_AE_MODE,{1}); put<uint8_t>(frame,ANDROID_CONTROL_AE_STATE,{2});
        for (auto tag : {ANDROID_FLASH_MODE,ANDROID_BLACK_LEVEL_LOCK,ANDROID_STATISTICS_FACE_DETECT_MODE,ANDROID_STATISTICS_SCENE_FLICKER,ANDROID_CONTROL_AE_LOCK,ANDROID_CONTROL_AE_PRECAPTURE_TRIGGER})
            put<uint8_t>(frame,tag,{0});
        if (!submitted && i>=12) {
            int rc=client->submitCaptureRequest(&req,request);
            printf("submit request %u after %u frames: %d\n",req.id,i,rc);
            submitted=(rc==0);
        }
        client->notifyInputBuffer(input,ns); meta=frame.getAndLock();
        client->notifyFrameMetadata(i+1,*meta); frame.unlock(meta);
    }
    fclose(burst);
    for (int i=0;i<100 && !listener.result;++i) usleep(100000);
    if (listener.result!=1) { puts("no successful result"); _Exit(1); }
    FILE *image=fopen("/run/output.nv21","wb");
    if (!image || fwrite(out.data(),1,out.size(),image)!=out.size() || fclose(image)) return 1;
    image = fopen("/run/output.rgb", "wb");
    if (!image || fprintf(image, "RGB8 %d %d 270\n", OW, OH) < 0) return 1;
    const auto clamp = [](int v) { return static_cast<uint8_t>(v < 0 ? 0 : v > 255 ? 255 : v); };
    std::vector<uint8_t> row(OW * 3);
    for (int y = 0; y < OH; ++y) {
        for (int x = 0; x < OW; ++x) {
            const int lum = out[y * OW + x];
            const int uv = OW * OH + (y / 2) * OW + (x & ~1);
            const int v = out[uv] - 128, u = out[uv + 1] - 128;
            row[3*x] = clamp(lum + ((359*v + 128) >> 8));
            row[3*x+1] = clamp(lum - ((88*u + 183*v + 128) >> 8));
            row[3*x+2] = clamp(lum + ((454*u + 128) >> 8));
        }
        if (fwrite(row.data(), 1, row.size(), image) != row.size()) return 1;
    }
    if (fclose(image)) return 1;
    manager->closeHdrPlusClient(std::move(client));
    return 0;
}
