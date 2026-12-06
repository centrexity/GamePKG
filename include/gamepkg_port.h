#ifndef GAMEPKG_PORT_H
#define GAMEPKG_PORT_H
/* Game-facing, versioned port ABI. No SDL, platform or GPU types.
 * All request/reply integers and IEEE floats are little endian byte fields,
 * not packed C structs. Every resource/grant ID is a host-issued uint64_t.
 * Transport/bootstrap functions are private to the GamePKG launcher.
 * The host must confine the game process; linking this client is not itself
 * protection against arbitrary native machine code. See docs/PORT_SERVICES.md.
 */
#include <stdint.h>
#include <stddef.h>
#include <string.h>
/* Direct-compiled SIMD backend selection stays inside this GamePKG-owned
 * header. Game code calls fixed-width helpers and never sees CPUID, target
 * architecture queries, pointers or platform intrinsics. */
#if defined(__AVX2__)
#include <immintrin.h>
#define GAMEPKG_SIMD_X86_AVX2 1
#endif
#if defined(__SSE2__) || defined(__x86_64__)
#include <emmintrin.h>
#define GAMEPKG_SIMD_X86_SSE2 1
#endif
#if defined(__aarch64__)
#include <arm_neon.h>
#define GAMEPKG_SIMD_AARCH64_NEON 1
#endif
#define GAMEPKG_SIMD_ABI 2u
#define GAMEPKG_PORT_ABI 1u
#define GAMEPKG_PORT_MAX_MESSAGE (16u*1024u*1024u)
#define GAMEPKG_PORT_INVALID -1
#define GAMEPKG_PORT_BUSY -2
#define GAMEPKG_PORT_FAILED -3
#define GAMEPKG_PORT_DENIED -4
#define GAMEPKG_PORT_UNSUPPORTED -5
#define GAMEPKG_PORT_COMMITTED_NOT_DURABLE -6
#define GAMEPKG_PORT_VERSION 0u
#define GAMEPKG_PORT_FILE_OPEN 1u
#define GAMEPKG_PORT_FILE_MODE_READ 0u
#define GAMEPKG_PORT_FILE_MODE_READ_WRITE_CREATE 1u
#define GAMEPKG_PORT_FILE_MODE_READ_WRITE_EXISTING 2u
#define GAMEPKG_PORT_FILE_MODE_CREATE_NEW 3u
#define GAMEPKG_PORT_FILE_READ 2u
#define GAMEPKG_PORT_FILE_WRITE 3u
#define GAMEPKG_PORT_FILE_CLOSE 4u
#define GAMEPKG_PORT_FILE_SIZE 5u
#define GAMEPKG_PORT_DIRECTORY_LIST 6u
#define GAMEPKG_PORT_DIRECTORY_CREATE 7u
#define GAMEPKG_PORT_FILE_REMOVE 8u
#define GAMEPKG_PORT_FILE_RESIZE 9u
#define GAMEPKG_PORT_WINDOW_COMMAND 10u
#define GAMEPKG_PORT_WINDOW_STATE 11u
#define GAMEPKG_PORT_TICK_WINDOW_CONTROL 71u /* operation/value u32; bool u32 reply */
/* Vendor-neutral presentation modes for tick window_control operations 11/12. */
#define GAMEPKG_PORT_PRESENTATION_FIXED 0u
#define GAMEPKG_PORT_PRESENTATION_ADAPTIVE 1u
#define GAMEPKG_PORT_PRESENTATION_UNCAPPED 2u
#define GAMEPKG_PORT_FILE_SYNC 12u
#define GAMEPKG_PORT_GRANTS 13u
#define GAMEPKG_PORT_FILE_REPLACE 14u
#define GAMEPKG_PORT_FILE_METADATA 15u
#define GAMEPKG_PORT_FILE_DUPLICATE 16u
#define GAMEPKG_PORT_FILE_EXISTS 17u
#define GAMEPKG_PORT_ROM_VIEW 19u
#define GAMEPKG_PORT_DIRECTORY_REMOVE 18u
#define GAMEPKG_PORT_MONOTONIC 60u
#define GAMEPKG_PORT_WAIT_UNTIL 61u
#define GAMEPKG_PORT_WAKE 62u
#define GAMEPKG_PORT_DIAGNOSTIC 63u /* level/code/count u32, <=32 values u64; sequence u64 */
#define GAMEPKG_PORT_DIAGNOSTIC_BYTES 64u /* level/code/byte-count u32, <=128 KiB bytes; sequence u64 */
#define GAMEPKG_PORT_LAUNCH_SETTINGS 67u /* empty request, eight option bytes; 255 means unspecified */
#define GAMEPKG_PORT_RUMBLE_FRAME 57u /* player/low/high u32, frame u64; one numbered VI field */
#define GAMEPKG_PORT_VI_CADENCE 58u /* standard u32; period u64, standard/fields u32 */
#define GAMEPKG_PORT_FONT_GLYPH 75u /* font/codepoint/size u32; width/height/advance u32 + RGBA8 */
#define GAMEPKG_PORT_J3D_STATE 156u /* template u32 + 48 state words; stable 32-byte identity */
#define GAMEPKG_PORT_J3D_RECALL 157u /* 32-byte identity; 48 canonical state words */
#define GAMEPKG_PORT_J3D_RASTER 175u /* identity + triangles/textures; RGBA8 frame */
#define GAMEPKG_PORT_J3D_PROFILE 176u /* 32-byte identity; deterministic compiler profile */
#define GAMEPKG_PORT_THP_FRAME 158u /* standard u32, start/field u64; field/deadline/callbacks */
#define GAMEPKG_PORT_THP_DISPLAY 159u /* width/height u32 + YUV420 planes; RGBA8 */
#define GAMEPKG_PORT_PRESENT_CONFIGURE 160u /* standard/flags/block/priority u32; empty */
#define GAMEPKG_PORT_PRESENT_QUERY 161u /* empty; standard/video-type/field/parity/now/pending */
#define GAMEPKG_PORT_PRESENT_ADVANCE 162u /* target ns u64; now/emitted u64 */
#define GAMEPKG_PORT_PRESENT_EVENTS 163u /* empty; repeated 24-byte presentation events */
#define GAMEPKG_PORT_PRESENT_CLEAR 164u /* empty; clear queued presentation events */
#define GAMEPKG_PORT_RUMBLE_STOP 165u /* player u32, frame u64; exact-frame cancellation */
#define GAMEPKG_PORT_JAUDIO_ALLOCATE 166u /* 7 u32; logical voice ID u32 */
#define GAMEPKG_PORT_JAUDIO_STOP 167u /* voice u32 or 0xffffffff for all */
#define GAMEPKG_PORT_JAUDIO_VOICE 168u /* id + pitch/pan + volume/expression/filter */
#define GAMEPKG_PORT_JAUDIO_AUTOMATION 169u /* id/count + 28-byte points */
#define GAMEPKG_PORT_JAUDIO_BUS 170u /* bus + parameters + route u32 */
#define GAMEPKG_PORT_JAUDIO_ADVANCE 171u /* tick u64 */
#define GAMEPKG_PORT_JAUDIO_NOTIFY 172u /* kind/channel/value u32 */
#define GAMEPKG_PORT_JAUDIO_DISC 173u /* pause/prepared u32 */
#define GAMEPKG_PORT_JAUDIO_EVENTS 174u /* repeated 24-byte typed events */
#define GAMEPKG_PORT_J3D_MATERIAL_IDENTITY_V2 177u /* template/version u32 + 226 state words; 32-byte identity */
#define GAMEPKG_PORT_J3D_MATERIAL_CREATE 178u /* 32-byte identity; material ID u64 */
#define GAMEPKG_PORT_J3D_MATERIAL_RECALL 179u /* material ID u64; identity + 904 state bytes */
#define GAMEPKG_PORT_J3D_MATERIAL_RELEASE 180u /* material ID u64; empty */
#define GAMEPKG_PORT_J3D_FRAMEBUFFER_CREATE 181u /* width/height/format u32; framebuffer ID u64 */
#define GAMEPKG_PORT_J3D_FRAMEBUFFER_CLEAR 182u /* fb u64 + flags/rgba/depth-bits/stencil u32; empty */
#define GAMEPKG_PORT_J3D_RASTER_V2 183u /* material/fb u64 + counts/mask u32 + v2 vertices/textures; masked planes */
#define GAMEPKG_PORT_J3D_PROFILE_V2 184u /* material ID u64; 32-byte profile */
#define GAMEPKG_PORT_CALLBACK_REGISTER 185u /* kind/logical ID u32; empty; host-invoked IDs only */
#define GAMEPKG_PORT_CALLBACK_CAPABILITIES 186u /* empty; masks/max-frames/flags u32 (16 bytes) */
#define GAMEPKG_PORT_HOST_VI_STATE 187u /* empty; field/parity/standard/ns/flags/reserved (32 bytes) */
#define GAMEPKG_PORT_HOST_AI_STATE 188u /* empty; rates/streams/flags + counters (32 bytes) */
#define GAMEPKG_PORT_CALLBACK_DRAIN 189u /* max-records/capacity u32; repeated 40-byte records */
#define GAMEPKG_PORT_CALLBACK_PCM_READ 190u /* seq/max-frames/capacity u32; 28-byte header + stereo PCM16LE */
#define GAMEPKG_PORT_THP_READ_STREAM_CREATE 191u /* grant/start/length u64 + chunk/slots/name-len u32 + name; stream ID u64 */
#define GAMEPKG_PORT_THP_READ_CHUNK 192u /* stream u64 + max-bytes/capacity u32; 44-byte header + bytes */
#define GAMEPKG_PORT_THP_READ_STATUS 193u /* stream u64; 48-byte timeline status */
#define GAMEPKG_PORT_THP_READ_RELEASE 194u /* stream u64; empty; stops the host worker */
#define GAMEPKG_PORT_FONT_ATLAS_CREATE 195u /* 24-byte header + RGBA8 + 32-byte glyphs + 12-byte kerns; font ID u64 */
#define GAMEPKG_PORT_FONT_ATLAS_GLYPH 196u /* font u64 + codepoint/scale u32; 24-byte metrics + RGBA8 */
#define GAMEPKG_PORT_FONT_ATLAS_MEASURE 197u /* font u64 + count/flags u32 + codepoints; 16-byte result */
#define GAMEPKG_PORT_FONT_ATLAS_RELEASE 198u /* font u64; empty; not idempotent */
#define GAMEPKG_PORT_J3D_STATE_V2_WORDS 226u
#define GAMEPKG_PORT_J3D_STATE_V2_BYTES 904u
#define GAMEPKG_PORT_J3D_IDENTITY_BYTES 32u
#define GAMEPKG_PORT_J3D_VERTEX_V2_WORDS 11u
#define GAMEPKG_PORT_J3D_VERTEX_V2_BYTES 44u
#define GAMEPKG_PORT_J3D_TEXTURE_V2_VOXELS 88u
#define GAMEPKG_PORT_J3D_TLUT_BYTES 512u
#define GAMEPKG_PORT_J3D_FRAMEBUFFER_MAX_DIMENSION 512u
#define GAMEPKG_PORT_CALLBACK_KIND_VI 1u
#define GAMEPKG_PORT_CALLBACK_KIND_DAC 2u
#define GAMEPKG_PORT_CALLBACK_KIND_AI 3u
#define GAMEPKG_PORT_CALLBACK_KIND_SUBFRAME 4u
#define GAMEPKG_PORT_CALLBACK_EVENT_BYTES 40u
#define GAMEPKG_PORT_MAX_DAC_FRAMES 560u
#define GAMEPKG_PORT_PCM_HEADER_BYTES 28u
#define GAMEPKG_PORT_PCM_FRAME_BYTES 4u
#define GAMEPKG_PORT_THP_CHUNK_HEADER_BYTES 44u
#define GAMEPKG_PORT_THP_STATUS_BYTES 48u
#define GAMEPKG_PORT_THP_MAX_CHUNK 65536u
#define GAMEPKG_PORT_THP_MAX_TOTAL 67108864u
#define GAMEPKG_PORT_THP_MAX_NAME 4096u
#define GAMEPKG_PORT_FONT_MAX_DIMENSION 1024u
#define GAMEPKG_PORT_FONT_MAX_PIXELS 4194304u
#define GAMEPKG_PORT_FONT_MAX_GLYPHS 512u
#define GAMEPKG_PORT_FONT_MAX_KERNS 8192u
#define GAMEPKG_PORT_FONT_MAX_MEASURE 4096u
#define GAMEPKG_PORT_FONT_GLYPH_RECORD_BYTES 32u
#define GAMEPKG_PORT_FONT_KERN_RECORD_BYTES 12u
#define GAMEPKG_PORT_FONT_GLYPH_REPLY_HEADER_BYTES 24u
#define GAMEPKG_PORT_FONT_KERN_FLAG 1u
#define GAMEPKG_PORT_CLOCK_SAMPLE 65u /* empty request; 4 LE u64: counter/frequency/uptime-ms/UTC100ns-since-1601; worker only */
#define GAMEPKG_PORT_PERFORMANCE_SAMPLE 66u /* empty request; 3 LE u64: counter/frequency/uptime-ms; worker only; never anchors calendar */
#define GAMEPKG_PORT_IMAGE_CREATE 20u
#define GAMEPKG_PORT_IMAGE_RELEASE 21u
#define GAMEPKG_PORT_PRESENT 22u
#define GAMEPKG_PORT_SAVE_VOLUME 23u
#define GAMEPKG_PORT_SAVE_DIRECTORY 24u
#define GAMEPKG_PORT_SAVE_FILE_INFO 25u
#define GAMEPKG_PORT_SAVE_FILE_SET_ATTRIBUTES 26u
#define GAMEPKG_PORT_AUDIO 30u
/* Four LE u32: format (0 PCM16), source rate (Hz), layout (0 mono / 1 stereo /
 * 2 explicit 5.1), capacity in source frames. Reply: LE u64 stream ID.
 * Rates: 22050, 24000, 32000, 44100, 48000. Others return UNSUPPORTED. */
#define GAMEPKG_PORT_AUDIO_STREAM_CREATE 130u
#define GAMEPKG_PORT_AUDIO_STREAM_SUBMIT 131u
#define GAMEPKG_PORT_AUDIO_STREAM_STATUS 132u
#define GAMEPKG_PORT_AUDIO_STREAM_CONTROL 133u
#define GAMEPKG_PORT_AUDIO_STREAM_RELEASE 134u
#define GAMEPKG_PORT_AUDIO_STREAM_GAIN 136u
#define GAMEPKG_PORT_AUDIO_RECORD_CREATE 137u
#define GAMEPKG_PORT_AUDIO_RECORD_READ 138u
#define GAMEPKG_PORT_AUDIO_RECORD_RELEASE 139u
#define GAMEPKG_PORT_VIEWPORT_PASS 129u
/* Operation 135 takes the 36-byte 122 sampler descriptor followed by one LE
 * u32 border color: 0 transparent black, 1 opaque black, 2 opaque white.
 * Address mode 3 is ClampToBorder on any axis and requires host support. */
#define GAMEPKG_PORT_BORDER_SAMPLER_CREATE 135u
#define GAMEPKG_PORT_CAPTURE_CREATE 140u
#define GAMEPKG_PORT_CAPTURE_READ 141u
#define GAMEPKG_PORT_CAPTURE_STATUS 142u
#define GAMEPKG_PORT_CAPTURE_RELEASE 143u
#define GAMEPKG_LOCAL_MAX_MESSAGE (1024u*1024u)
#define GAMEPKG_GRANT_ASSETS 1u
#define GAMEPKG_GRANT_SAVE 2u
#define GAMEPKG_GRANT_ROM 3u
#define GAMEPKG_GRANT_RAM_CACHE 4u
#define GAMEPKG_GRANT_PREVIOUS_SAVE 5u
#define GAMEPKG_GRANT_GAME_DATA 6u
#define GAMEPKG_LOCAL_VERSION 0u
#define GAMEPKG_LOCAL_WINDOWS 1u
#define GAMEPKG_LOCAL_COMMIT 2u
#define GAMEPKG_LOCAL_PROTECT 3u
#define GAMEPKG_LOCAL_DECOMMIT 4u
#define GAMEPKG_LOCAL_READ 5u
#define GAMEPKG_LOCAL_WRITE 6u
#define GAMEPKG_LOCAL_SPAWN 10u
#define GAMEPKG_LOCAL_JOIN 11u
#define GAMEPKG_LOCAL_CANCEL 12u
#define GAMEPKG_LOCAL_RESUME 13u
#define GAMEPKG_LOCAL_CURRENT_TASK 14u
#define GAMEPKG_LOCAL_PAGE_STATES 17u
#define GAMEPKG_LOCAL_MAX_QUERY_PAGES 256u
#define GAMEPKG_LOCAL_PAGE_UNCOMMITTED 0u
#define GAMEPKG_LOCAL_PAGE_NO_ACCESS 1u
#define GAMEPKG_LOCAL_PAGE_READ_ONLY 2u
#define GAMEPKG_LOCAL_PAGE_READ_WRITE 3u
#define GAMEPKG_LOCAL_EVENT 20u
#define GAMEPKG_LOCAL_MUTEX 21u
#define GAMEPKG_LOCAL_SIGNAL 22u
#define GAMEPKG_LOCAL_WAIT 23u
#define GAMEPKG_LOCAL_UNLOCK 24u
#define GAMEPKG_LOCAL_RELEASE_SYNC 25u
#define GAMEPKG_LOCAL_MUTEX_LOCK 26u /* mutex ID u64 + timeout ms u32 (0..1000); empty reply; events reject without consumption */
#define GAMEPKG_LOCAL_EVENT_WAIT 27u /* event ID u64 + timeout ms u32 (0..1000); empty reply; cancellable, never acquires a mutex */
#define GAMEPKG_LOCAL_EVENT_STATE 28u /* event ID u64; LE u32 manual + u32 signaled; non-consuming, no lifetime extension */
#define GAMEPKG_LOCAL_SYNC_RELEASE 49u /* ID u64 + actual kind u32 (1 event/2 mutex/3 semaphore); empty reply; typed cancelled-task cleanup, held mutex Busy */
#define GAMEPKG_LOCAL_MUTEX_STATE 48u /* ID u64; LE u32 locked/owned_by_caller/abandoned/depth; non-consuming, no ownership or lifetime grant */
#define GAMEPKG_LOCAL_WAIT_MANY 47u /* count/all/ms u32, then 1..64 (ID u64, kind u32); index/reason u32, reason 1=acquired abandoned mutex */
#define GAMEPKG_LOCAL_WAIT_EVENT 1u
#define GAMEPKG_LOCAL_WAIT_MUTEX 2u
#define GAMEPKG_LOCAL_WAIT_SEMAPHORE 3u
#define GAMEPKG_LOCAL_WAIT_TASK 4u
#define GAMEPKG_LOCAL_SEMAPHORE_CREATE 43u /* LE u32 initial + maximum (1..INT32_MAX); opaque ID u64 */
#define GAMEPKG_LOCAL_SEMAPHORE_RELEASE 44u /* ID u64 + positive permits u32; previous count u32, atomic */
#define GAMEPKG_LOCAL_SEMAPHORE_WAIT 45u /* ID u64 + timeout ms u32 (0..1000); typed, cancellable; empty reply */
#define GAMEPKG_LOCAL_SEMAPHORE_STATE 46u /* ID u64; count + maximum u32; copied observation, no lease */
/* Empty request; exactly counter/frequency/uptime_ms, three LE u64. */
#define GAMEPKG_LOCAL_PERFORMANCE_SAMPLE 38u
#define GAMEPKG_LOCAL_CLOCK_STATE 39u /* empty; counter/frequency/uptime-ms/generation, four LE u64 */
#define GAMEPKG_LOCAL_CLOCK_WAIT 40u /* deadline/frequency/generation, three LE u64; state + LE u32 reason */
#define GAMEPKG_LOCAL_CLOCK_WAKE 41u /* empty; nonzero generation LE u64; one timing lane per runtime */
#define GAMEPKG_NETWORK_INTERFACES 14u
#define GAMEPKG_PORT_INPUT_EVENTS 40u
#define GAMEPKG_PORT_GAMEPAD_STATE 41u
#define GAMEPKG_PORT_KEY_STATE 42u
#define GAMEPKG_PORT_POINTER_STATE 43u
#define GAMEPKG_PORT_TOUCH_CONTACTS 44u
#define GAMEPKG_PORT_RUMBLE 45u
#define GAMEPKG_PORT_INPUT_DEVICES 46u
#define GAMEPKG_PORT_NETWORK 50u
#define GAMEPKG_PORT_BUFFER_CREATE 100u
#define GAMEPKG_PORT_BUFFER_WRITE 101u
#define GAMEPKG_PORT_TEXTURE_CREATE 102u
#define GAMEPKG_PORT_TEXTURE_WRITE 103u
#define GAMEPKG_PORT_GPU_RELEASE 104u
#define GAMEPKG_PORT_DRAW_INDEXED 105u
#define GAMEPKG_PORT_TARGET_CREATE 106u
#define GAMEPKG_PORT_TARGET_COPY 107u
#define GAMEPKG_PORT_TARGET_PASS 108u
#define GAMEPKG_PORT_TARGET_PRESENT 109u
#define GAMEPKG_PORT_TARGET_CLEAR_RECT 110u
#define GAMEPKG_PORT_VISIBILITY_CREATE 111u
#define GAMEPKG_PORT_VISIBILITY_POLL 113u
#define GAMEPKG_PORT_TARGET_QUERY_PASS 115u
#define GAMEPKG_PORT_TARGET_COPY_TEXTURE 116u
#define GAMEPKG_PORT_DEPTH_CREATE 118u
#define GAMEPKG_PORT_TARGET_DEPTH 119u
#define GAMEPKG_PORT_TARGET_CLEAR_STENCIL 120u
#define GAMEPKG_PORT_SAMPLER_CREATE 122u
#define GAMEPKG_PORT_TARGET_STATE_PASS 123u
#define GAMEPKG_PORT_TARGET_READBACK 124u
#define GAMEPKG_PORT_READBACK_POLL 125u
#define GAMEPKG_PORT_NVI1_VALIDATE 126u
#define GAMEPKG_PORT_PIPELINE_PREPARE 127u
#define GAMEPKG_PORT_PIPELINE_POLL 128u
#define GAMEPKG_PORT_VERTEX_BUFFER 0u
#define GAMEPKG_PORT_INDEX_BUFFER 1u
#define GAMEPKG_PORT_UNIFORM_BUFFER 2u
#define GAMEPKG_PORT_SAMPLER_LINEAR 1u
#define GAMEPKG_PORT_SAMPLER_REPEAT_U 2u
#define GAMEPKG_PORT_SAMPLER_MIRROR_U 4u
#define GAMEPKG_PORT_SAMPLER_REPEAT_V 8u
#define GAMEPKG_PORT_SAMPLER_MIRROR_V 16u
#define GAMEPKG_PORT_SAMPLER_REPEAT_W 32u
#define GAMEPKG_PORT_SAMPLER_MIRROR_W 64u
#ifdef __cplusplus
extern "C" {
#endif
/* Trusted child-local UTF-8 validator used by generated bindings. Buffers must
 * remain readable/immutable; no pointers cross the private service transport. */
/* mode 0 validates UTF-8; mode 1 also rejects empty/dot components,
 * separators and Unicode controls. Unknown modes are Invalid. */
int32_t gamepkg_port_utf8_validate(const uint8_t *bytes, uint32_t length, uint32_t mode);
/* Nonnegative: reply byte count. Negative: one of the status values above.
 * The trusted client serializes concurrent callers. BUSY is retryable;
 * transport failure permanently disconnects the client, with no fallback to
 * game-owned OS APIs. Buffers must be valid for their declared length.
 */
int32_t gamepkg_port_call(uint32_t operation, const uint8_t *request,
    uint32_t length, uint8_t *reply, uint32_t capacity);
/* Child-local trusted runtime, a separate namespace; never a remote syscall.
 * Bootstrap fixes windows/tasks. The game receives no native pointers/handles.
 * Local 9 gather / 15 scatter: LE count u32 (1..32), then count descriptors
 * (opaque window ID, offset, positive byte count: three u64). Gather ends at
 * the header and returns concatenated bytes. Scatter appends exact payload;
 * later aliased destinations win. Total payload <=1 MiB; complete request and
 * reply each <=1 MiB. All ranges/rights are checked before any access/mutation.
 * These are RAM copies inside this confined process, never device/OS access.
 * Local 16 task finished: exact LE task ID u64; result bool u32 (0/1).
 * Non-consuming snapshot; no wait, resume, cancellation, join result or OS ID.
 * Local 17 page states: exact LE window ID u64, offset u64, page count u32,
 * reserved-zero u32. Offset is 4 KiB aligned, count 1..256. Reply is count bytes:
 * 0 uncommitted, 1 committed/no-access, 2 read-only, 3 read/write. Copied under
 * the memory lock; no page/data/protection mutation or native address disclosure.
 * The snapshot does not retain memory rights or guarantee later access.
 * Query states differ from Local 3 protection modes (0 no-access, 1 RO, 2 RW).
 */
int32_t gamepkg_local_call(uint32_t operation,const uint8_t *request,
    uint32_t length,uint8_t *reply,uint32_t capacity);
#ifdef __cplusplus
}
#endif
static inline void gamepkg_port_put_u32(uint8_t *p, uint32_t v) {
    p[0]=(uint8_t)v; p[1]=(uint8_t)(v>>8); p[2]=(uint8_t)(v>>16); p[3]=(uint8_t)(v>>24);
}
static inline uint32_t gamepkg_port_get_u32(const uint8_t *p) {
    return (uint32_t)p[0]|((uint32_t)p[1]<<8)|((uint32_t)p[2]<<16)|((uint32_t)p[3]<<24);
}
static inline void gamepkg_port_put_u64(uint8_t *p, uint64_t v) {
    gamepkg_port_put_u32(p,(uint32_t)v);gamepkg_port_put_u32(p+4,(uint32_t)(v>>32));
}
static inline uint64_t gamepkg_port_get_u64(const uint8_t *p) {
    return (uint64_t)gamepkg_port_get_u32(p)|((uint64_t)gamepkg_port_get_u32(p+4)<<32);
}
/* Ops 177-184: reviewed v2 J3D/GX state, framebuffers and raster replies. */
static inline int32_t gamepkg_j3d_material_identity_v2(uint32_t template_index,const uint32_t state[GAMEPKG_PORT_J3D_STATE_V2_WORDS],uint8_t identity[GAMEPKG_PORT_J3D_IDENTITY_BYTES]) {
    uint8_t request[8u+GAMEPKG_PORT_J3D_STATE_V2_BYTES];
    uint32_t i;
    int32_t result;
    if (state==NULL || identity==NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,template_index);
    gamepkg_port_put_u32(request+4,2u);
    for (i=0;i<GAMEPKG_PORT_J3D_STATE_V2_WORDS;++i) gamepkg_port_put_u32(request+8u+i*4u,state[i]);
    result = gamepkg_port_call(GAMEPKG_PORT_J3D_MATERIAL_IDENTITY_V2,request,(uint32_t)sizeof request,identity,GAMEPKG_PORT_J3D_IDENTITY_BYTES);
    return result==(int32_t)GAMEPKG_PORT_J3D_IDENTITY_BYTES ? result : (result<0 ? result : GAMEPKG_PORT_FAILED);
}
static inline int32_t gamepkg_j3d_material_create(const uint8_t identity[GAMEPKG_PORT_J3D_IDENTITY_BYTES],uint64_t *material) {
    uint8_t reply[8];
    int32_t result;
    if (identity==NULL || material==NULL) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_J3D_MATERIAL_CREATE,identity,GAMEPKG_PORT_J3D_IDENTITY_BYTES,reply,8);
    if (result<0) return result;
    if (result!=8) return GAMEPKG_PORT_FAILED;
    *material = gamepkg_port_get_u64(reply);
    return 8;
}
static inline int32_t gamepkg_j3d_material_recall(uint64_t material,uint8_t identity[GAMEPKG_PORT_J3D_IDENTITY_BYTES],uint32_t state[GAMEPKG_PORT_J3D_STATE_V2_WORDS]) {
    uint8_t reply[GAMEPKG_PORT_J3D_IDENTITY_BYTES+GAMEPKG_PORT_J3D_STATE_V2_BYTES];
    uint32_t i;
    int32_t result;
    if (identity==NULL || state==NULL) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_J3D_MATERIAL_RECALL,(const uint8_t *)&material,8,reply,(uint32_t)sizeof reply);
    if (result<0) return result;
    if (result!=(int32_t)sizeof reply) return GAMEPKG_PORT_FAILED;
    memcpy(identity,reply,GAMEPKG_PORT_J3D_IDENTITY_BYTES);
    for (i=0;i<GAMEPKG_PORT_J3D_STATE_V2_WORDS;++i) state[i]=gamepkg_port_get_u32(reply+GAMEPKG_PORT_J3D_IDENTITY_BYTES+i*4u);
    return result;
}
static inline int32_t gamepkg_j3d_material_release(uint64_t material) {
    int32_t result = gamepkg_port_call(GAMEPKG_PORT_J3D_MATERIAL_RELEASE,(const uint8_t *)&material,8,NULL,0);
    return result==0 ? 0 : (result<0 ? result : GAMEPKG_PORT_FAILED);
}
static inline int32_t gamepkg_j3d_framebuffer_create(uint32_t width,uint32_t height,uint32_t format,uint64_t *framebuffer) {
    uint8_t request[12],reply[8];
    int32_t result;
    if (framebuffer==NULL || width==0u || height==0u
        || width>GAMEPKG_PORT_J3D_FRAMEBUFFER_MAX_DIMENSION
        || height>GAMEPKG_PORT_J3D_FRAMEBUFFER_MAX_DIMENSION || format>2u) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,width);
    gamepkg_port_put_u32(request+4,height);
    gamepkg_port_put_u32(request+8,format);
    result = gamepkg_port_call(GAMEPKG_PORT_J3D_FRAMEBUFFER_CREATE,request,12,reply,8);
    if (result<0) return result;
    if (result!=8) return GAMEPKG_PORT_FAILED;
    *framebuffer = gamepkg_port_get_u64(reply);
    return 8;
}
static inline int32_t gamepkg_j3d_framebuffer_clear(uint64_t framebuffer,uint32_t flags,uint32_t rgba,uint32_t depth_bits,uint32_t stencil) {
    uint8_t request[24];
    if (flags>7u || stencil>255u) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u64(request,framebuffer);
    gamepkg_port_put_u32(request+8,flags);
    gamepkg_port_put_u32(request+12,rgba);
    gamepkg_port_put_u32(request+16,depth_bits);
    gamepkg_port_put_u32(request+20,stencil);
    return gamepkg_port_call(GAMEPKG_PORT_J3D_FRAMEBUFFER_CLEAR,request,24,NULL,0);
}
static inline int32_t gamepkg_j3d_raster_v2_header(uint8_t *request,uint64_t material,uint64_t framebuffer,uint32_t triangles,uint32_t textures,uint32_t reply_mask) {
    if (request==NULL || triangles>512u || textures>8u || reply_mask>7u) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u64(request,material);
    gamepkg_port_put_u64(request+8,framebuffer);
    gamepkg_port_put_u32(request+16,triangles);
    gamepkg_port_put_u32(request+20,textures);
    gamepkg_port_put_u32(request+24,reply_mask);
    return 28;
}
static inline int32_t gamepkg_j3d_raster_v2_vertex(uint8_t *at,uint32_t x_bits,uint32_t y_bits,uint32_t z_bits,uint32_t w_bits,uint32_t u_bits,uint32_t v_bits,uint32_t lod_bits,uint32_t ndl_bits,uint32_t fog_bits,uint32_t color,uint32_t nbt) {
    uint32_t i;
    const uint32_t words[GAMEPKG_PORT_J3D_VERTEX_V2_WORDS]={x_bits,y_bits,z_bits,w_bits,u_bits,v_bits,lod_bits,ndl_bits,fog_bits,color,nbt};
    if (at==NULL) return GAMEPKG_PORT_INVALID;
    for (i=0;i<GAMEPKG_PORT_J3D_VERTEX_V2_WORDS;++i) gamepkg_port_put_u32(at+i*4u,words[i]);
    return GAMEPKG_PORT_J3D_VERTEX_V2_BYTES;
}
static inline int32_t gamepkg_j3d_raster_v2_texture(uint8_t *at,const uint8_t base[64],const uint8_t mip1[16],const uint8_t mip2[4],uint32_t tlut_format,const uint8_t *tlut,uint32_t tlut_len) {
    if (at==NULL || base==NULL || mip1==NULL || mip2==NULL || tlut_format>3u) return GAMEPKG_PORT_INVALID;
    if ((tlut_format==0u && tlut_len!=0u) || (tlut_format!=0u && tlut_len!=GAMEPKG_PORT_J3D_TLUT_BYTES)) return GAMEPKG_PORT_INVALID;
    if (tlut_len!=0u && tlut==NULL) return GAMEPKG_PORT_INVALID;
    memcpy(at,base,64);
    memcpy(at+64,mip1,16);
    memcpy(at+80,mip2,4);
    gamepkg_port_put_u32(at+84,tlut_format);
    gamepkg_port_put_u32(at+88,tlut_len);
    if (tlut_len!=0u) memcpy(at+92,tlut,tlut_len);
    return (int32_t)(GAMEPKG_PORT_J3D_TEXTURE_V2_VOXELS+tlut_len);
}
static inline int32_t gamepkg_j3d_raster_v2(const uint8_t *request,uint32_t request_bytes,uint8_t *reply,uint32_t capacity,uint32_t reply_mask,uint32_t pixels) {
    uint32_t need;
    int32_t result;
    if (request==NULL || reply_mask>7u || pixels>(GAMEPKG_PORT_J3D_FRAMEBUFFER_MAX_DIMENSION*GAMEPKG_PORT_J3D_FRAMEBUFFER_MAX_DIMENSION)) return GAMEPKG_PORT_INVALID;
    need = ((reply_mask&1u)!=0u ? pixels*4u : 0u)
        + ((reply_mask&2u)!=0u ? pixels*4u : 0u)
        + ((reply_mask&4u)!=0u ? pixels : 0u);
    if (need!=0u && reply==NULL) return GAMEPKG_PORT_INVALID;
    if (capacity<need) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_J3D_RASTER_V2,request,request_bytes,reply,need);
    return result<0 ? result : ((uint32_t)result==need ? result : GAMEPKG_PORT_FAILED);
}
static inline int32_t gamepkg_j3d_profile_v2(uint64_t material,uint8_t profile[GAMEPKG_PORT_J3D_IDENTITY_BYTES]) {
    int32_t result;
    if (profile==NULL) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_J3D_PROFILE_V2,(const uint8_t *)&material,8,profile,GAMEPKG_PORT_J3D_IDENTITY_BYTES);
    return result==(int32_t)GAMEPKG_PORT_J3D_IDENTITY_BYTES ? result : (result<0 ? result : GAMEPKG_PORT_FAILED);
}
/* Ops 185-190: host-invoked logical callbacks and copied timing facts. */
static inline int32_t gamepkg_callback_register(uint32_t kind,uint32_t logical_id) {
    uint8_t request[8];
    if (kind<GAMEPKG_PORT_CALLBACK_KIND_VI || kind>GAMEPKG_PORT_CALLBACK_KIND_SUBFRAME || logical_id==0u) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,kind);
    gamepkg_port_put_u32(request+4,logical_id);
    return gamepkg_port_call(GAMEPKG_PORT_CALLBACK_REGISTER,request,8,NULL,0);
}
static inline int32_t gamepkg_callback_capabilities(uint32_t *supported,uint32_t *active,uint32_t *max_frames,uint32_t *flags) {
    uint8_t reply[16];
    int32_t result;
    if (supported==NULL || active==NULL || max_frames==NULL || flags==NULL) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_CALLBACK_CAPABILITIES,NULL,0,reply,16);
    if (result<0) return result;
    if (result!=16) return GAMEPKG_PORT_FAILED;
    *supported = gamepkg_port_get_u32(reply);
    *active = gamepkg_port_get_u32(reply+4);
    *max_frames = gamepkg_port_get_u32(reply+8);
    *flags = gamepkg_port_get_u32(reply+12);
    if (*supported!=0x1eu || (*active & ~*supported)!=0u || *max_frames==0u || (*flags&~1u)!=0u) return GAMEPKG_PORT_FAILED;
    return 16;
}
static inline int32_t gamepkg_host_vi_state(uint64_t *field,uint32_t *parity,uint32_t *standard,uint64_t *present_ns,uint32_t *source_flags) {
    uint8_t reply[32];
    int32_t result;
    if (field==NULL || parity==NULL || standard==NULL || present_ns==NULL || source_flags==NULL) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_HOST_VI_STATE,NULL,0,reply,32);
    if (result<0) return result;
    if (result!=32 || gamepkg_port_get_u32(reply+28)!=0u) return GAMEPKG_PORT_FAILED;
    *field = gamepkg_port_get_u64(reply);
    *parity = gamepkg_port_get_u32(reply+8);
    *standard = gamepkg_port_get_u32(reply+12);
    *present_ns = gamepkg_port_get_u64(reply+16);
    *source_flags = gamepkg_port_get_u32(reply+24);
    return 32;
}
static inline int32_t gamepkg_host_ai_state(uint32_t *output_rate,uint32_t *dac_rate,uint32_t *running,uint32_t *flags,uint64_t *mixed_frames,uint64_t *consumed_samples) {
    uint8_t reply[32];
    int32_t result;
    if (output_rate==NULL || dac_rate==NULL || running==NULL || flags==NULL || mixed_frames==NULL || consumed_samples==NULL) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_HOST_AI_STATE,NULL,0,reply,32);
    if (result<0) return result;
    if (result!=32) return GAMEPKG_PORT_FAILED;
    *output_rate = gamepkg_port_get_u32(reply);
    *dac_rate = gamepkg_port_get_u32(reply+4);
    *running = gamepkg_port_get_u32(reply+8);
    *flags = gamepkg_port_get_u32(reply+12);
    *mixed_frames = gamepkg_port_get_u64(reply+16);
    *consumed_samples = gamepkg_port_get_u64(reply+24);
    return 32;
}
static inline int32_t gamepkg_callback_drain(uint32_t max_records,uint8_t *records,uint32_t capacity) {
    uint8_t request[8];
    int32_t result;
    if (max_records==0u || records==NULL || capacity==0u || capacity>GAMEPKG_PORT_MAX_MESSAGE
        || capacity%GAMEPKG_PORT_CALLBACK_EVENT_BYTES!=0u) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,max_records);
    gamepkg_port_put_u32(request+4,capacity);
    result = gamepkg_port_call(GAMEPKG_PORT_CALLBACK_DRAIN,request,8,records,capacity);
    return result<0 ? result : ((uint32_t)result%GAMEPKG_PORT_CALLBACK_EVENT_BYTES!=0u ? GAMEPKG_PORT_FAILED : result);
}
static inline int32_t gamepkg_callback_pcm_read(uint32_t seq,uint32_t max_frames,uint8_t *reply,uint32_t capacity) {
    uint8_t request[12];
    uint32_t frames;
    int32_t result;
    if (reply==NULL || max_frames==0u || max_frames>GAMEPKG_PORT_MAX_DAC_FRAMES
        || capacity>GAMEPKG_PORT_MAX_MESSAGE
        || capacity<GAMEPKG_PORT_PCM_HEADER_BYTES+GAMEPKG_PORT_PCM_FRAME_BYTES*max_frames) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,seq);
    gamepkg_port_put_u32(request+4,max_frames);
    gamepkg_port_put_u32(request+8,capacity);
    result = gamepkg_port_call(GAMEPKG_PORT_CALLBACK_PCM_READ,request,12,reply,capacity);
    if (result<0) return result;
    if ((uint32_t)result<GAMEPKG_PORT_PCM_HEADER_BYTES) return GAMEPKG_PORT_FAILED;
    frames = gamepkg_port_get_u32(reply+16);
    if (frames==0u || frames>max_frames || gamepkg_port_get_u32(reply+12)!=2u
        || gamepkg_port_get_u32(reply+24)!=0u
        || (uint32_t)result!=GAMEPKG_PORT_PCM_HEADER_BYTES+GAMEPKG_PORT_PCM_FRAME_BYTES*frames) return GAMEPKG_PORT_FAILED;
    return result;
}
/* Ops 191-194: host-owned THP read-ahead over reviewed read-only grants. */
static inline int32_t gamepkg_thp_read_stream_create(uint64_t grant,uint64_t start,uint64_t length,uint32_t chunk,uint32_t slots,const uint8_t *name,uint32_t name_len,uint64_t *stream) {
    uint8_t request[36u+GAMEPKG_PORT_THP_MAX_NAME],reply[8];
    int32_t result;
    if (grant==0u || stream==NULL || name==NULL || name_len==0u || name_len>GAMEPKG_PORT_THP_MAX_NAME
        || chunk==0u || chunk>GAMEPKG_PORT_THP_MAX_CHUNK || slots<2u || slots>4u
        || length==0u || length>GAMEPKG_PORT_THP_MAX_TOTAL || start>~(uint64_t)0-length) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u64(request,grant);
    gamepkg_port_put_u64(request+8,start);
    gamepkg_port_put_u64(request+16,length);
    gamepkg_port_put_u32(request+24,chunk);
    gamepkg_port_put_u32(request+28,slots);
    gamepkg_port_put_u32(request+32,name_len);
    memcpy(request+36,name,name_len);
    result = gamepkg_port_call(GAMEPKG_PORT_THP_READ_STREAM_CREATE,request,36u+name_len,reply,8);
    if (result<0) return result;
    if (result!=8) return GAMEPKG_PORT_FAILED;
    *stream = gamepkg_port_get_u64(reply);
    return 8;
}
static inline int32_t gamepkg_thp_read_chunk(uint64_t stream,uint32_t max_bytes,uint8_t *reply,uint32_t capacity) {
    uint8_t request[16];
    uint32_t bytes;
    int32_t result;
    if (reply==NULL || stream==0u || max_bytes==0u || max_bytes>GAMEPKG_PORT_THP_MAX_CHUNK
        || capacity>GAMEPKG_PORT_MAX_MESSAGE
        || capacity<GAMEPKG_PORT_THP_CHUNK_HEADER_BYTES+max_bytes) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u64(request,stream);
    gamepkg_port_put_u32(request+8,max_bytes);
    gamepkg_port_put_u32(request+12,capacity);
    result = gamepkg_port_call(GAMEPKG_PORT_THP_READ_CHUNK,request,16,reply,capacity);
    if (result<0) return result;
    if ((uint32_t)result<GAMEPKG_PORT_THP_CHUNK_HEADER_BYTES) return GAMEPKG_PORT_FAILED;
    bytes = gamepkg_port_get_u32(reply+16);
    if (bytes==0u || bytes>max_bytes || gamepkg_port_get_u32(reply+40)!=0u || gamepkg_port_get_u32(reply+20)>7u
        || (uint32_t)result!=GAMEPKG_PORT_THP_CHUNK_HEADER_BYTES+bytes) return GAMEPKG_PORT_FAILED;
    return result;
}
static inline int32_t gamepkg_thp_read_status(uint64_t stream,uint8_t status[GAMEPKG_PORT_THP_STATUS_BYTES]) {
    int32_t result;
    if (status==NULL || stream==0u) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_THP_READ_STATUS,(const uint8_t *)&stream,8,status,GAMEPKG_PORT_THP_STATUS_BYTES);
    if (result<0) return result;
    if (result!=(int32_t)GAMEPKG_PORT_THP_STATUS_BYTES || gamepkg_port_get_u64(status)!=stream
        || gamepkg_port_get_u32(status+28)>7u) return GAMEPKG_PORT_FAILED;
    return result;
}
static inline int32_t gamepkg_thp_read_release(uint64_t stream) {
    int32_t result;
    if (stream==0u) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_THP_READ_RELEASE,(const uint8_t *)&stream,8,NULL,0);
    return result==0 ? 0 : (result<0 ? result : GAMEPKG_PORT_FAILED);
}
/* Ops 195-198: copied RGBA8 font atlases and measured glyph runs. */
static inline int32_t gamepkg_font_atlas_create(uint32_t width,uint32_t height,const uint8_t *rgba,const uint8_t *glyphs,uint32_t glyph_count,const uint8_t *kerns,uint32_t kern_count,uint64_t *font) {
    uint32_t pixels,request_bytes;
    uint8_t request[24u+GAMEPKG_PORT_FONT_MAX_PIXELS+GAMEPKG_PORT_FONT_MAX_GLYPHS*32u+GAMEPKG_PORT_FONT_MAX_KERNS*12u],reply[8];
    int32_t result;
    if (font==NULL || rgba==NULL || width==0u || height==0u
        || width>GAMEPKG_PORT_FONT_MAX_DIMENSION || height>GAMEPKG_PORT_FONT_MAX_DIMENSION
        || glyph_count>GAMEPKG_PORT_FONT_MAX_GLYPHS || kern_count>GAMEPKG_PORT_FONT_MAX_KERNS
        || (glyph_count!=0u && glyphs==NULL) || (kern_count!=0u && kerns==NULL)) return GAMEPKG_PORT_INVALID;
    pixels = width*height*4u;
    if (pixels==0u || pixels>GAMEPKG_PORT_FONT_MAX_PIXELS) return GAMEPKG_PORT_INVALID;
    request_bytes = 24u+pixels+glyph_count*32u+kern_count*12u;
    if (request_bytes>GAMEPKG_PORT_MAX_MESSAGE) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,width);
    gamepkg_port_put_u32(request+4,height);
    gamepkg_port_put_u32(request+8,glyph_count);
    gamepkg_port_put_u32(request+12,kern_count);
    gamepkg_port_put_u32(request+16,0);
    gamepkg_port_put_u32(request+20,0);
    memcpy(request+24,rgba,pixels);
    if (glyph_count!=0u) memcpy(request+24u+pixels,glyphs,glyph_count*32u);
    if (kern_count!=0u) memcpy(request+24u+pixels+glyph_count*32u,kerns,kern_count*12u);
    result = gamepkg_port_call(GAMEPKG_PORT_FONT_ATLAS_CREATE,request,request_bytes,reply,8);
    if (result<0) return result;
    if (result!=8) return GAMEPKG_PORT_FAILED;
    *font = gamepkg_port_get_u64(reply);
    return 8;
}
static inline int32_t gamepkg_font_glyph_record(uint8_t *at,uint32_t codepoint,uint32_t x,uint32_t y,uint32_t w,uint32_t h,uint32_t advance,int32_t bearing_x,int32_t bearing_y) {
    if (at==NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(at,codepoint);
    gamepkg_port_put_u32(at+4,x);
    gamepkg_port_put_u32(at+8,y);
    gamepkg_port_put_u32(at+12,w);
    gamepkg_port_put_u32(at+16,h);
    gamepkg_port_put_u32(at+20,advance);
    gamepkg_port_put_u32(at+24,(uint32_t)bearing_x);
    gamepkg_port_put_u32(at+28,(uint32_t)bearing_y);
    return GAMEPKG_PORT_FONT_GLYPH_RECORD_BYTES;
}
static inline int32_t gamepkg_font_kern_record(uint8_t *at,uint32_t first,uint32_t second,int32_t offset) {
    if (at==NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(at,first);
    gamepkg_port_put_u32(at+4,second);
    gamepkg_port_put_u32(at+8,(uint32_t)offset);
    return GAMEPKG_PORT_FONT_KERN_RECORD_BYTES;
}
static inline int32_t gamepkg_font_atlas_glyph(uint64_t font,uint32_t codepoint,uint32_t scale,uint8_t *reply,uint32_t capacity) {
    uint8_t request[16];
    uint32_t width,height,pixels,needed;
    int32_t result;
    if (reply==NULL || font==0u || scale>4u || capacity<GAMEPKG_PORT_FONT_GLYPH_REPLY_HEADER_BYTES || capacity>GAMEPKG_PORT_MAX_MESSAGE) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u64(request,font);
    gamepkg_port_put_u32(request+8,codepoint);
    gamepkg_port_put_u32(request+12,scale);
    result = gamepkg_port_call(GAMEPKG_PORT_FONT_ATLAS_GLYPH,request,16,reply,capacity);
    if (result<0) return result;
    if ((uint32_t)result<GAMEPKG_PORT_FONT_GLYPH_REPLY_HEADER_BYTES || gamepkg_port_get_u32(reply+20)!=0u) return GAMEPKG_PORT_FAILED;
    width = gamepkg_port_get_u32(reply);
    height = gamepkg_port_get_u32(reply+4);
    if ((uint64_t)width*(uint64_t)height*4u>GAMEPKG_PORT_FONT_MAX_PIXELS) return GAMEPKG_PORT_FAILED;
    pixels = width*height*4u;
    needed = GAMEPKG_PORT_FONT_GLYPH_REPLY_HEADER_BYTES+pixels;
    return (uint32_t)result==needed ? result : GAMEPKG_PORT_FAILED;
}
static inline int32_t gamepkg_font_atlas_measure(uint64_t font,const uint32_t *codepoints,uint32_t count,uint32_t flags,uint32_t *advance,uint32_t *glyph_count) {
    uint8_t request[16u+GAMEPKG_PORT_FONT_MAX_MEASURE*4u],reply[16];
    uint32_t i;
    int32_t result;
    if (advance==NULL || glyph_count==NULL || font==0u || count>GAMEPKG_PORT_FONT_MAX_MEASURE
        || (count!=0u && codepoints==NULL) || (flags&~GAMEPKG_PORT_FONT_KERN_FLAG)!=0u) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u64(request,font);
    gamepkg_port_put_u32(request+8,count);
    gamepkg_port_put_u32(request+12,flags);
    for (i=0;i<count;++i) gamepkg_port_put_u32(request+16u+i*4u,codepoints[i]);
    result = gamepkg_port_call(GAMEPKG_PORT_FONT_ATLAS_MEASURE,request,16u+count*4u,reply,16);
    if (result<0) return result;
    if (result!=16 || gamepkg_port_get_u32(reply+8)!=0u || gamepkg_port_get_u32(reply+12)!=0u) return GAMEPKG_PORT_FAILED;
    *advance = gamepkg_port_get_u32(reply);
    *glyph_count = gamepkg_port_get_u32(reply+4);
    return 16;
}
static inline int32_t gamepkg_font_atlas_release(uint64_t font) {
    int32_t result;
    if (font==0u) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_FONT_ATLAS_RELEASE,(const uint8_t *)&font,8,NULL,0);
    return result==0 ? 0 : (result<0 ? result : GAMEPKG_PORT_FAILED);
}
/* One exact motor pulse for one numbered VI field. Replayed frames are rejected. */
static inline int32_t gamepkg_rumble_frame(uint32_t player,uint16_t low,uint16_t high,uint64_t frame) {
    uint8_t request[20];
    if (player >= 4u || frame == 0u) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,player);
    gamepkg_port_put_u32(request+4,(uint32_t)low);
    gamepkg_port_put_u32(request+8,(uint32_t)high);
    gamepkg_port_put_u64(request+12,frame);
    return gamepkg_port_call(GAMEPKG_PORT_RUMBLE_FRAME,request,20,NULL,0);
}
/* Host-pinned VI period; no wall-clock or host-display calibration. */
static inline int32_t gamepkg_vi_cadence(uint32_t standard,uint64_t *period_ns,uint32_t *fields_per_frame) {
    uint8_t reply[16];
    int32_t result;
    if (period_ns == NULL || fields_per_frame == NULL) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_VI_CADENCE,(const uint8_t *)&standard,4,reply,16);
    if (result != 16) return result < 0 ? result : GAMEPKG_PORT_FAILED;
    *period_ns = gamepkg_port_get_u64(reply);
    if (gamepkg_port_get_u32(reply+8) != standard) return GAMEPKG_PORT_FAILED;
    *fields_per_frame = gamepkg_port_get_u32(reply+12);
    if (*period_ns == 0u || *fields_per_frame == 0u) return GAMEPKG_PORT_FAILED;
    return 16;
}
/* Host-owned bitmap glyph. reply must have 12 + 5*size*7*size*4 bytes. The
 * first three LE u32 words are width, height and advance; RGBA8 follows. */
static inline int32_t gamepkg_font_glyph(uint32_t font,uint32_t codepoint,uint32_t size,uint8_t *reply,uint32_t capacity) {
    uint8_t request[12];
    uint32_t needed;
    int32_t result;
    if (font != 0u || size == 0u || size > 32u || reply == NULL) return GAMEPKG_PORT_INVALID;
    needed = 12u + (5u*size)*(7u*size)*4u;
    if (capacity < needed) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,font);
    gamepkg_port_put_u32(request+4,codepoint);
    gamepkg_port_put_u32(request+8,size);
    result = gamepkg_port_call(GAMEPKG_PORT_FONT_GLYPH,request,12,reply,needed);
    if (result < 0) return result;
    if ((uint32_t)result != needed || gamepkg_port_get_u32(reply) != 5u*size
        || gamepkg_port_get_u32(reply+4) != 7u*size) return GAMEPKG_PORT_FAILED;
    return result;
}
/* Host-reviewed J3D/GX state identity and exact canonical recall. */
static inline int32_t gamepkg_j3d_state(uint32_t template_index,const uint32_t state[48],uint8_t identity[32]) {
    uint8_t request[196];
    uint32_t i;
    int32_t result;
    if (state == NULL || identity == NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,template_index);
    for (i=0;i<48u;++i) gamepkg_port_put_u32(request+4+i*4,state[i]);
    result = gamepkg_port_call(GAMEPKG_PORT_J3D_STATE,request,196,identity,32);
    return result == 32 ? 32 : (result < 0 ? result : GAMEPKG_PORT_FAILED);
}
static inline int32_t gamepkg_j3d_recall(const uint8_t identity[32],uint32_t state[48]) {
    uint8_t reply[192];
    uint32_t i;
    int32_t result;
    if (identity == NULL || state == NULL) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_J3D_RECALL,identity,32,reply,192);
    if (result < 0) return result;
    if (result != 192) return GAMEPKG_PORT_FAILED;
    for (i=0;i<48u;++i) state[i]=gamepkg_port_get_u32(reply+i*4);
    return 192;
}
/* THP frame cadence and fixed-point GX/TEV YUV presentation. */
static inline int32_t gamepkg_thp_frame(uint32_t standard,uint64_t start_ns,uint64_t field,uint64_t *deadline_ns,uint32_t *callbacks) {
    uint8_t request[20],reply[24];
    int32_t result;
    if (deadline_ns == NULL || callbacks == NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,standard);
    gamepkg_port_put_u64(request+4,start_ns);
    gamepkg_port_put_u64(request+12,field);
    result = gamepkg_port_call(GAMEPKG_PORT_THP_FRAME,request,20,reply,24);
    if (result < 0) return result;
    if (result != 24 || gamepkg_port_get_u64(reply)!=field
        || gamepkg_port_get_u32(reply+20)!=0u) return GAMEPKG_PORT_FAILED;
    *deadline_ns = gamepkg_port_get_u64(reply+8);
    *callbacks = gamepkg_port_get_u32(reply+16);
    if (*callbacks == 0u) return GAMEPKG_PORT_FAILED;
    return 24;
}
/* planes is one contiguous Y plane followed by U and V quarter planes.
 * request must have 8 + 1.5*luma writable bytes and is reused by the helper. */
static inline int32_t gamepkg_thp_display(uint32_t width,uint32_t height,const uint8_t *planes,uint8_t *request,uint32_t request_capacity,uint8_t *rgba,uint32_t capacity) {
    uint32_t luma,chroma,needed,request_bytes,offset;
    int32_t result;
    if (width==0u || height==0u || width>2048u || height>2048u
        || (width&1u)!=0u || (height&1u)!=0u || planes==NULL || request==NULL || rgba==NULL) return GAMEPKG_PORT_INVALID;
    luma = width*height;
    chroma = luma/4u;
    needed = luma*4u;
    request_bytes = 8u+luma+chroma*2u;
    if (capacity < needed || request_capacity < request_bytes
        || request_bytes > GAMEPKG_PORT_MAX_MESSAGE) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,width);
    gamepkg_port_put_u32(request+4,height);
    for (offset=0;offset<luma+chroma*2u;++offset) request[8u+offset]=planes[offset];
    result = gamepkg_port_call(GAMEPKG_PORT_THP_DISPLAY,request,request_bytes,rgba,needed);
    return result < 0 ? result : ((uint32_t)result==needed ? (int32_t)needed : GAMEPKG_PORT_FAILED);
}
/* Deterministic J3D/GX raster execution. Build requests with fixed-width
 * fields; the host never accepts a game pointer, shader or native handle. */
static inline int32_t gamepkg_j3d_profile(const uint8_t identity[32],uint8_t profile[32]) {
    int32_t result;
    if (identity==NULL || profile==NULL) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_J3D_PROFILE,identity,32,profile,32);
    return result < 0 ? result : ((uint32_t)result==32u ? (int32_t)32 : GAMEPKG_PORT_FAILED);
}
static inline int32_t gamepkg_j3d_raster_header(uint8_t *request,const uint8_t identity[32],uint32_t width,uint32_t height,uint32_t triangles,uint32_t textures,uint32_t clear) {
    if (request==NULL || identity==NULL) return GAMEPKG_PORT_INVALID;
    memcpy(request,identity,32);
    gamepkg_port_put_u32(request+32,width);
    gamepkg_port_put_u32(request+36,height);
    gamepkg_port_put_u32(request+40,triangles);
    gamepkg_port_put_u32(request+44,textures);
    gamepkg_port_put_u32(request+48,clear);
    return 52;
}
static inline uint32_t gamepkg_f32_bits(float value) {
    uint32_t bits;
    memcpy(&bits,&value,4);
    return bits;
}
static inline uint32_t gamepkg_j3d_nbt(int8_t normal_x,int8_t normal_y,int8_t tangent_x,int8_t tangent_y) {
    const uint8_t bytes[4]={(uint8_t)normal_x,(uint8_t)normal_y,(uint8_t)tangent_x,(uint8_t)tangent_y};
    uint32_t bits;
    memcpy(&bits,bytes,4);
    return bits;
}
static inline int32_t gamepkg_j3d_raster_vertex(uint8_t *at,float x,float y,float z,float u,float v,float lod,float ndl,float fog,uint32_t color,uint32_t nbt) {
    if (at==NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(at,gamepkg_f32_bits(x));
    gamepkg_port_put_u32(at+4,gamepkg_f32_bits(y));
    gamepkg_port_put_u32(at+8,gamepkg_f32_bits(z));
    gamepkg_port_put_u32(at+12,gamepkg_f32_bits(u));
    gamepkg_port_put_u32(at+16,gamepkg_f32_bits(v));
    gamepkg_port_put_u32(at+20,gamepkg_f32_bits(lod));
    gamepkg_port_put_u32(at+24,gamepkg_f32_bits(ndl));
    gamepkg_port_put_u32(at+28,gamepkg_f32_bits(fog));
    gamepkg_port_put_u32(at+32,color);
    gamepkg_port_put_u32(at+36,nbt);
    return 40;
}
static inline int32_t gamepkg_j3d_raster_texture(uint8_t *at,const uint8_t texels[84]) {
    if (at==NULL || texels==NULL) return GAMEPKG_PORT_INVALID;
    memcpy(at,texels,84);
    return 84;
}
static inline int32_t gamepkg_j3d_raster_call(const uint8_t *request,uint32_t request_bytes,uint8_t *rgba,uint32_t rgba_bytes) {
    if (request==NULL || rgba==NULL) return GAMEPKG_PORT_INVALID;
    return gamepkg_port_call(GAMEPKG_PORT_J3D_RASTER,request,request_bytes,rgba,rgba_bytes);
}
/* Deterministic VI/DAC presentation clocks and callbacks. Events are drained;
 * the host never invokes a game pointer or an operating-system callback. */
static inline int32_t gamepkg_present_configure(uint32_t standard,uint32_t flags,uint32_t block_samples,uint32_t priority) {
    uint8_t request[16];
    gamepkg_port_put_u32(request,standard);
    gamepkg_port_put_u32(request+4,flags);
    gamepkg_port_put_u32(request+8,block_samples);
    gamepkg_port_put_u32(request+12,priority);
    return gamepkg_port_call(GAMEPKG_PORT_PRESENT_CONFIGURE,request,16,NULL,0);
}
static inline int32_t gamepkg_present_query(uint32_t *standard,uint32_t *video_type,uint64_t *field,uint32_t *parity,uint64_t *now_ns,uint32_t *pending) {
    uint8_t reply[32];
    int32_t result;
    if (standard==NULL || video_type==NULL || field==NULL || parity==NULL || now_ns==NULL || pending==NULL) return GAMEPKG_PORT_INVALID;
    result = gamepkg_port_call(GAMEPKG_PORT_PRESENT_QUERY,NULL,0,reply,32);
    if (result < 0) return result;
    if (result!=32) return GAMEPKG_PORT_FAILED;
    *standard=gamepkg_port_get_u32(reply);
    *video_type=gamepkg_port_get_u32(reply+4);
    *field=gamepkg_port_get_u64(reply+8);
    *parity=gamepkg_port_get_u32(reply+16);
    *now_ns=gamepkg_port_get_u64(reply+20);
    *pending=gamepkg_port_get_u32(reply+28);
    return 32;
}
static inline int32_t gamepkg_present_advance(uint64_t target_ns,uint64_t *now_ns,uint64_t *emitted) {
    uint8_t request[8],reply[16];
    int32_t result;
    if (now_ns==NULL || emitted==NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u64(request,target_ns);
    result = gamepkg_port_call(GAMEPKG_PORT_PRESENT_ADVANCE,request,8,reply,16);
    if (result < 0) return result;
    if (result!=16) return GAMEPKG_PORT_FAILED;
    *now_ns=gamepkg_port_get_u64(reply);
    *emitted=gamepkg_port_get_u64(reply+8);
    return 16;
}
static inline int32_t gamepkg_present_events(uint8_t *events,uint32_t capacity) {
    if (events==NULL || (capacity%24u)!=0u) return GAMEPKG_PORT_INVALID;
    return gamepkg_port_call(GAMEPKG_PORT_PRESENT_EVENTS,NULL,0,events,capacity);
}
static inline int32_t gamepkg_present_clear(void) {
    return gamepkg_port_call(GAMEPKG_PORT_PRESENT_CLEAR,NULL,0,NULL,0);
}
static inline int32_t gamepkg_rumble_stop(uint32_t player,uint64_t frame) {
    uint8_t request[12];
    gamepkg_port_put_u32(request,player);
    gamepkg_port_put_u64(request+4,frame);
    return gamepkg_port_call(GAMEPKG_PORT_RUMBLE_STOP,request,12,NULL,0);
}
/* JAudio-style reviewed voice, bus and event controls. */
static inline int32_t gamepkg_jaudio_allocate(uint32_t priority,uint32_t bus,int32_t pitch,int32_t pan,uint32_t volume,uint32_t expression,uint32_t filter,uint32_t *id) {
    uint8_t request[28],reply[4];
    int32_t result;
    if (id==NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,priority);
    gamepkg_port_put_u32(request+4,bus);
    gamepkg_port_put_u32(request+8,(uint32_t)pitch);
    gamepkg_port_put_u32(request+12,(uint32_t)pan);
    gamepkg_port_put_u32(request+16,volume);
    gamepkg_port_put_u32(request+20,expression);
    gamepkg_port_put_u32(request+24,filter);
    result = gamepkg_port_call(GAMEPKG_PORT_JAUDIO_ALLOCATE,request,28,reply,4);
    if (result < 0) return result;
    if (result!=4) return GAMEPKG_PORT_FAILED;
    *id=gamepkg_port_get_u32(reply);
    return 4;
}
static inline int32_t gamepkg_jaudio_stop(uint32_t id) {
    uint8_t request[4];
    gamepkg_port_put_u32(request,id);
    return gamepkg_port_call(GAMEPKG_PORT_JAUDIO_STOP,request,4,NULL,0);
}
static inline int32_t gamepkg_jaudio_voice(uint32_t id,int32_t pitch,int32_t pan,uint32_t volume,uint32_t expression,uint32_t filter) {
    uint8_t request[24];
    gamepkg_port_put_u32(request,id);
    gamepkg_port_put_u32(request+4,(uint32_t)pitch);
    gamepkg_port_put_u32(request+8,(uint32_t)pan);
    gamepkg_port_put_u32(request+12,volume);
    gamepkg_port_put_u32(request+16,expression);
    gamepkg_port_put_u32(request+20,filter);
    return gamepkg_port_call(GAMEPKG_PORT_JAUDIO_VOICE,request,24,NULL,0);
}
static inline int32_t gamepkg_jaudio_point(uint8_t *request,uint32_t index,uint64_t tick,int32_t pitch,int32_t pan,uint32_t volume,uint32_t expression,uint32_t filter) {
    uint8_t *at=request+8+(size_t)index*28;
    gamepkg_port_put_u64(at,tick);
    gamepkg_port_put_u32(at+8,(uint32_t)pitch);
    gamepkg_port_put_u32(at+12,(uint32_t)pan);
    gamepkg_port_put_u32(at+16,volume);
    gamepkg_port_put_u32(at+20,expression);
    gamepkg_port_put_u32(at+24,filter);
    return 28;
}
static inline int32_t gamepkg_jaudio_automation(uint32_t id,const uint8_t *points,uint32_t count) {
    uint8_t request[8+16*28];
    if (count==0u || count>16u || points==NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,id);
    gamepkg_port_put_u32(request+4,count);
    memcpy(request+8,points,(size_t)count*28u);
    return gamepkg_port_call(GAMEPKG_PORT_JAUDIO_AUTOMATION,request,8+(size_t)count*28u,NULL,0);
}
static inline int32_t gamepkg_jaudio_bus(uint32_t bus,int32_t pitch,int32_t pan,uint32_t volume,uint32_t expression,uint32_t filter,uint32_t pan_power,uint32_t pan_switch,uint32_t volume_mode,uint32_t oscillator,uint32_t route) {
    uint8_t request[44];
    gamepkg_port_put_u32(request,bus);
    gamepkg_port_put_u32(request+4,(uint32_t)pitch);
    gamepkg_port_put_u32(request+8,(uint32_t)pan);
    gamepkg_port_put_u32(request+12,volume);
    gamepkg_port_put_u32(request+16,expression);
    gamepkg_port_put_u32(request+20,filter);
    gamepkg_port_put_u32(request+24,pan_power);
    gamepkg_port_put_u32(request+28,pan_switch);
    gamepkg_port_put_u32(request+32,volume_mode);
    gamepkg_port_put_u32(request+36,oscillator);
    gamepkg_port_put_u32(request+40,route);
    return gamepkg_port_call(GAMEPKG_PORT_JAUDIO_BUS,request,44,NULL,0);
}
static inline int32_t gamepkg_jaudio_advance(uint64_t tick) {
    uint8_t request[8];
    gamepkg_port_put_u64(request,tick);
    return gamepkg_port_call(GAMEPKG_PORT_JAUDIO_ADVANCE,request,8,NULL,0);
}
static inline int32_t gamepkg_jaudio_notify(uint32_t kind,uint32_t channel,uint32_t value) {
    uint8_t request[12];
    gamepkg_port_put_u32(request,kind);
    gamepkg_port_put_u32(request+4,channel);
    gamepkg_port_put_u32(request+8,value);
    return gamepkg_port_call(GAMEPKG_PORT_JAUDIO_NOTIFY,request,12,NULL,0);
}
static inline int32_t gamepkg_jaudio_disc(uint32_t pause,uint32_t prepared) {
    uint8_t request[8];
    gamepkg_port_put_u32(request,pause);
    gamepkg_port_put_u32(request+4,prepared);
    return gamepkg_port_call(GAMEPKG_PORT_JAUDIO_DISC,request,8,NULL,0);
}
static inline int32_t gamepkg_jaudio_events(uint8_t *events,uint32_t capacity) {
    if (events==NULL || (capacity%24u)!=0u) return GAMEPKG_PORT_INVALID;
    return gamepkg_port_call(GAMEPKG_PORT_JAUDIO_EVENTS,NULL,0,events,capacity);
}
/* Fixed-width, directly compiled SIMD helpers. Inputs/outputs are ordinary
 * fixed-width arrays, never native handles or wire structs. Reductions use a
 * fixed lane order so every reviewed backend returns the same value. */
static inline void gamepkg_simd_u32x4_add(const uint32_t a[4],const uint32_t b[4],uint32_t out[4]) {
#if defined(GAMEPKG_SIMD_X86_SSE2)
    __m128i av=_mm_loadu_si128((const __m128i *)a);
    __m128i bv=_mm_loadu_si128((const __m128i *)b);
    _mm_storeu_si128((__m128i *)out,_mm_add_epi32(av,bv));
#elif defined(GAMEPKG_SIMD_AARCH64_NEON)
    uint32x4_t value=vaddq_u32(vld1q_u32(a),vld1q_u32(b));
    vst1q_u32(out,value);
#else
    unsigned i;
    for (i=0;i<4;i++) out[i]=a[i]+b[i];
#endif
}
static inline void gamepkg_simd_u32x8_add(const uint32_t a[8],const uint32_t b[8],uint32_t out[8]) {
#if defined(GAMEPKG_SIMD_X86_AVX2)
    __m256i av=_mm256_loadu_si256((const __m256i *)a);
    __m256i bv=_mm256_loadu_si256((const __m256i *)b);
    _mm256_storeu_si256((__m256i *)out,_mm256_add_epi32(av,bv));
#else
    gamepkg_simd_u32x4_add(a,b,out);
    gamepkg_simd_u32x4_add(a+4,b+4,out+4);
#endif
}
static inline void gamepkg_simd_f32x4_add(const float a[4],const float b[4],float out[4]) {
#if defined(GAMEPKG_SIMD_X86_SSE2)
    __m128 av=_mm_loadu_ps(a);
    __m128 bv=_mm_loadu_ps(b);
    _mm_storeu_ps(out,_mm_add_ps(av,bv));
#elif defined(GAMEPKG_SIMD_AARCH64_NEON)
    float32x4_t value=vaddq_f32(vld1q_f32(a),vld1q_f32(b));
    vst1q_f32(out,value);
#else
    unsigned i;
    for (i=0;i<4;i++) out[i]=a[i]+b[i];
#endif
}
static inline void gamepkg_simd_f32x4_mul(const float a[4],const float b[4],float out[4]) {
#if defined(GAMEPKG_SIMD_X86_SSE2)
    __m128 av=_mm_loadu_ps(a);
    __m128 bv=_mm_loadu_ps(b);
    _mm_storeu_ps(out,_mm_mul_ps(av,bv));
#elif defined(GAMEPKG_SIMD_AARCH64_NEON)
    float32x4_t value=vmulq_f32(vld1q_f32(a),vld1q_f32(b));
    vst1q_f32(out,value);
#else
    unsigned i;
    for (i=0;i<4;i++) out[i]=a[i]*b[i];
#endif
}
static inline void gamepkg_simd_f32x8_add(const float a[8],const float b[8],float out[8]) {
#if defined(GAMEPKG_SIMD_X86_AVX2)
    __m256 av=_mm256_loadu_ps(a);
    __m256 bv=_mm256_loadu_ps(b);
    _mm256_storeu_ps(out,_mm256_add_ps(av,bv));
#else
    gamepkg_simd_f32x4_add(a,b,out);
    gamepkg_simd_f32x4_add(a+4,b+4,out+4);
#endif
}
static inline void gamepkg_simd_f32x8_mul(const float a[8],const float b[8],float out[8]) {
#if defined(GAMEPKG_SIMD_X86_AVX2)
    __m256 av=_mm256_loadu_ps(a);
    __m256 bv=_mm256_loadu_ps(b);
    _mm256_storeu_ps(out,_mm256_mul_ps(av,bv));
#else
    gamepkg_simd_f32x4_mul(a,b,out);
    gamepkg_simd_f32x4_mul(a+4,b+4,out+4);
#endif
}
static inline uint32_t gamepkg_simd_u32x8_wrapping_sum(const uint32_t v[8]) {
    uint32_t total=0;
    unsigned i;
    for (i=0;i<8;i++) total+=v[i];
    return total;
}
static inline float gamepkg_simd_f32x4_sum(const float v[4]) {
    return ((v[0]+v[1])+v[2])+v[3];
}
static inline float gamepkg_simd_f32x8_sum(const float v[8]) {
    float total=v[0];
    unsigned i;
    for (i=1;i<8;i++) total+=v[i];
    return total;
}
static inline void gamepkg_simd_f32x4_sub(const float a[4],const float b[4],float out[4]) {
#if defined(GAMEPKG_SIMD_X86_SSE2)
    __m128 av=_mm_loadu_ps(a),bv=_mm_loadu_ps(b);
    _mm_storeu_ps(out,_mm_sub_ps(av,bv));
#elif defined(GAMEPKG_SIMD_AARCH64_NEON)
    vst1q_f32(out,vsubq_f32(vld1q_f32(a),vld1q_f32(b)));
#else
    unsigned i; for(i=0;i<4;i++) out[i]=a[i]-b[i];
#endif
}
static inline void gamepkg_simd_f32x4_div(const float a[4],const float b[4],float out[4]) {
#if defined(GAMEPKG_SIMD_X86_SSE2)
    __m128 av=_mm_loadu_ps(a),bv=_mm_loadu_ps(b);
    _mm_storeu_ps(out,_mm_div_ps(av,bv));
#elif defined(GAMEPKG_SIMD_AARCH64_NEON)
    vst1q_f32(out,vdivq_f32(vld1q_f32(a),vld1q_f32(b)));
#else
    unsigned i; for(i=0;i<4;i++) out[i]=a[i]/b[i];
#endif
}
static inline void gamepkg_simd_f32x8_sub(const float a[8],const float b[8],float out[8]) {
#if defined(GAMEPKG_SIMD_X86_AVX2)
    __m256 av=_mm256_loadu_ps(a),bv=_mm256_loadu_ps(b);
    _mm256_storeu_ps(out,_mm256_sub_ps(av,bv));
#else
    gamepkg_simd_f32x4_sub(a,b,out); gamepkg_simd_f32x4_sub(a+4,b+4,out+4);
#endif
}
static inline void gamepkg_simd_f32x8_div(const float a[8],const float b[8],float out[8]) {
#if defined(GAMEPKG_SIMD_X86_AVX2)
    __m256 av=_mm256_loadu_ps(a),bv=_mm256_loadu_ps(b);
    _mm256_storeu_ps(out,_mm256_div_ps(av,bv));
#else
    gamepkg_simd_f32x4_div(a,b,out); gamepkg_simd_f32x4_div(a+4,b+4,out+4);
#endif
}
static inline void gamepkg_simd_u32x4_sub(const uint32_t a[4],const uint32_t b[4],uint32_t out[4]) {
#if defined(GAMEPKG_SIMD_X86_SSE2)
    __m128i av=_mm_loadu_si128((const __m128i *)a),bv=_mm_loadu_si128((const __m128i *)b);
    _mm_storeu_si128((__m128i *)out,_mm_sub_epi32(av,bv));
#elif defined(GAMEPKG_SIMD_AARCH64_NEON)
    vst1q_u32(out,vsubq_u32(vld1q_u32(a),vld1q_u32(b)));
#else
    unsigned i; for(i=0;i<4;i++) out[i]=a[i]-b[i];
#endif
}
static inline void gamepkg_simd_u32x4_and(const uint32_t a[4],const uint32_t b[4],uint32_t out[4]) {
#if defined(GAMEPKG_SIMD_X86_SSE2)
    __m128i av=_mm_loadu_si128((const __m128i *)a),bv=_mm_loadu_si128((const __m128i *)b);
    _mm_storeu_si128((__m128i *)out,_mm_and_si128(av,bv));
#elif defined(GAMEPKG_SIMD_AARCH64_NEON)
    vst1q_u32(out,vandq_u32(vld1q_u32(a),vld1q_u32(b)));
#else
    unsigned i; for(i=0;i<4;i++) out[i]=a[i]&b[i];
#endif
}
static inline void gamepkg_simd_u32x4_or(const uint32_t a[4],const uint32_t b[4],uint32_t out[4]) {
#if defined(GAMEPKG_SIMD_X86_SSE2)
    __m128i av=_mm_loadu_si128((const __m128i *)a),bv=_mm_loadu_si128((const __m128i *)b);
    _mm_storeu_si128((__m128i *)out,_mm_or_si128(av,bv));
#elif defined(GAMEPKG_SIMD_AARCH64_NEON)
    vst1q_u32(out,vorrq_u32(vld1q_u32(a),vld1q_u32(b)));
#else
    unsigned i; for(i=0;i<4;i++) out[i]=a[i]|b[i];
#endif
}
static inline void gamepkg_simd_u32x4_xor(const uint32_t a[4],const uint32_t b[4],uint32_t out[4]) {
#if defined(GAMEPKG_SIMD_X86_SSE2)
    __m128i av=_mm_loadu_si128((const __m128i *)a),bv=_mm_loadu_si128((const __m128i *)b);
    _mm_storeu_si128((__m128i *)out,_mm_xor_si128(av,bv));
#elif defined(GAMEPKG_SIMD_AARCH64_NEON)
    vst1q_u32(out,veorq_u32(vld1q_u32(a),vld1q_u32(b)));
#else
    unsigned i; for(i=0;i<4;i++) out[i]=a[i]^b[i];
#endif
}
static inline void gamepkg_simd_u32x8_sub(const uint32_t a[8],const uint32_t b[8],uint32_t out[8]) {
#if defined(GAMEPKG_SIMD_X86_AVX2)
    __m256i av=_mm256_loadu_si256((const __m256i *)a),bv=_mm256_loadu_si256((const __m256i *)b);
    _mm256_storeu_si256((__m256i *)out,_mm256_sub_epi32(av,bv));
#else
    gamepkg_simd_u32x4_sub(a,b,out); gamepkg_simd_u32x4_sub(a+4,b+4,out+4);
#endif
}
static inline void gamepkg_simd_u32x8_and(const uint32_t a[8],const uint32_t b[8],uint32_t out[8]) {
#if defined(GAMEPKG_SIMD_X86_AVX2)
    __m256i av=_mm256_loadu_si256((const __m256i *)a),bv=_mm256_loadu_si256((const __m256i *)b);
    _mm256_storeu_si256((__m256i *)out,_mm256_and_si256(av,bv));
#else
    gamepkg_simd_u32x4_and(a,b,out); gamepkg_simd_u32x4_and(a+4,b+4,out+4);
#endif
}
static inline void gamepkg_simd_u32x8_or(const uint32_t a[8],const uint32_t b[8],uint32_t out[8]) {
#if defined(GAMEPKG_SIMD_X86_AVX2)
    __m256i av=_mm256_loadu_si256((const __m256i *)a),bv=_mm256_loadu_si256((const __m256i *)b);
    _mm256_storeu_si256((__m256i *)out,_mm256_or_si256(av,bv));
#else
    gamepkg_simd_u32x4_or(a,b,out); gamepkg_simd_u32x4_or(a+4,b+4,out+4);
#endif
}
static inline void gamepkg_simd_u32x8_xor(const uint32_t a[8],const uint32_t b[8],uint32_t out[8]) {
#if defined(GAMEPKG_SIMD_X86_AVX2)
    __m256i av=_mm256_loadu_si256((const __m256i *)a),bv=_mm256_loadu_si256((const __m256i *)b);
    _mm256_storeu_si256((__m256i *)out,_mm256_xor_si256(av,bv));
#else
    gamepkg_simd_u32x4_xor(a,b,out); gamepkg_simd_u32x4_xor(a+4,b+4,out+4);
#endif
}
static inline void gamepkg_simd_u32x4_shl(const uint32_t v[4],uint32_t bits,uint32_t out[4]) {
    unsigned i; bits&=31u; for(i=0;i<4;i++) out[i]=v[i]<<bits;
}
static inline void gamepkg_simd_u32x4_shr(const uint32_t v[4],uint32_t bits,uint32_t out[4]) {
    unsigned i; bits&=31u; for(i=0;i<4;i++) out[i]=v[i]>>bits;
}
static inline void gamepkg_simd_u32x8_shl(const uint32_t v[8],uint32_t bits,uint32_t out[8]) {
    unsigned i; bits&=31u; for(i=0;i<8;i++) out[i]=v[i]<<bits;
}
static inline void gamepkg_simd_u32x8_shr(const uint32_t v[8],uint32_t bits,uint32_t out[8]) {
    unsigned i; bits&=31u; for(i=0;i<8;i++) out[i]=v[i]>>bits;
}
static inline void gamepkg_simd_f32x4_abs(const float v[4],float out[4]) {
    unsigned i; for(i=0;i<4;i++) out[i]=v[i]<0.0f?-v[i]:v[i];
}
static inline void gamepkg_simd_f32x8_abs(const float v[8],float out[8]) {
    unsigned i; for(i=0;i<8;i++) out[i]=v[i]<0.0f?-v[i]:v[i];
}
static inline void gamepkg_simd_f32x4_neg(const float v[4],float out[4]) {
    unsigned i; for(i=0;i<4;i++) out[i]=-v[i];
}
static inline void gamepkg_simd_f32x8_neg(const float v[8],float out[8]) {
    unsigned i; for(i=0;i<8;i++) out[i]=-v[i];
}
static inline void gamepkg_simd_f32x4_mul_add(const float a[4],const float b[4],const float c[4],float out[4]) {
    float ab[4]; gamepkg_simd_f32x4_mul(a,b,ab); gamepkg_simd_f32x4_add(ab,c,out);
}
static inline void gamepkg_simd_f32x8_mul_add(const float a[8],const float b[8],const float c[8],float out[8]) {
    float ab[8]; gamepkg_simd_f32x8_mul(a,b,ab); gamepkg_simd_f32x8_add(ab,c,out);
}
static inline uint32_t gamepkg_simd_u32x4_wrapping_sum(const uint32_t v[4]) {
    return v[0]+v[1]+v[2]+v[3];
}
static inline float gamepkg_simd_f32x4_product(const float v[4]) {
    return ((v[0]*v[1])*v[2])*v[3];
}
static inline float gamepkg_simd_f32x8_product(const float v[8]) {
    float total=v[0]; unsigned i; for(i=1;i<8;i++) total*=v[i]; return total;
}
static inline float gamepkg_simd_f32x4_dot(const float a[4],const float b[4]) {
    float product[4]; gamepkg_simd_f32x4_mul(a,b,product); return gamepkg_simd_f32x4_sum(product);
}
static inline float gamepkg_simd_f32x8_dot(const float a[8],const float b[8]) {
    float product[8]; gamepkg_simd_f32x8_mul(a,b,product); return gamepkg_simd_f32x8_sum(product);
}
static inline float gamepkg_simd_f32x4_min(const float v[4]) {
    float total=v[0]; unsigned i;
    for(i=1;i<4;i++) {
        if(total!=total) return total;
        if(v[i]!=v[i]) return v[i];
        total=total<v[i]?total:v[i];
    }
    return total;
}
static inline float gamepkg_simd_f32x4_max(const float v[4]) {
    float total=v[0]; unsigned i;
    for(i=1;i<4;i++) {
        if(total!=total) return total;
        if(v[i]!=v[i]) return v[i];
        total=total>v[i]?total:v[i];
    }
    return total;
}
static inline float gamepkg_simd_f32x8_min(const float v[8]) {
    float total=v[0]; unsigned i;
    for(i=1;i<8;i++) {
        if(total!=total) return total;
        if(v[i]!=v[i]) return v[i];
        total=total<v[i]?total:v[i];
    }
    return total;
}
static inline float gamepkg_simd_f32x8_max(const float v[8]) {
    float total=v[0]; unsigned i;
    for(i=1;i<8;i++) {
        if(total!=total) return total;
        if(v[i]!=v[i]) return v[i];
        total=total>v[i]?total:v[i];
    }
    return total;
}
/* Zero on success; on error, *stream is unchanged. stream must be writable. */
static inline int32_t gamepkg_port_audio_stream_create_with_rate(
    uint32_t sample_rate, uint32_t layout, uint32_t frames, uint64_t *stream) {
    uint8_t request[16], reply[8];
    gamepkg_port_put_u32(request,0);
    gamepkg_port_put_u32(request+4,sample_rate);
    gamepkg_port_put_u32(request+8,layout);
    gamepkg_port_put_u32(request+12,frames);
    int32_t result=gamepkg_port_call(GAMEPKG_PORT_AUDIO_STREAM_CREATE,request,16,reply,8);
    if (result<0) return result;
    if (result!=8) return GAMEPKG_PORT_FAILED;
    *stream=gamepkg_port_get_u64(reply);
    return 0;
}
static inline int32_t gamepkg_port_audio_stream_create(
    uint32_t layout, uint32_t frames, uint64_t *stream) {
    return gamepkg_port_audio_stream_create_with_rate(48000u,layout,frames,stream);
}
static inline int32_t gamepkg_port_file_read(uint64_t file, uint64_t offset, uint8_t *out, uint32_t length) {
    uint8_t request[20];
    gamepkg_port_put_u64(request,file);gamepkg_port_put_u64(request+8,offset);gamepkg_port_put_u32(request+16,length);
    return gamepkg_port_call(GAMEPKG_PORT_FILE_READ,request,20,out,length);
}
static inline int32_t gamepkg_port_window(uint32_t command,uint32_t value) {
    uint8_t request[8];gamepkg_port_put_u32(request,command);gamepkg_port_put_u32(request+4,value);
    return gamepkg_port_call(GAMEPKG_PORT_WINDOW_COMMAND,request,command==4u?4u:8u,0,0);
}
/* Committed desktop VSync preference from window_control operations 9/10.
 * Reads need no gesture; a false availability result is DENIED. Writes require
 * a fresh action and commit only with a successful game tick. */
static inline int32_t gamepkg_window_vsync_preference(uint32_t *enabled) {
    uint8_t request[8],reply[4];
    int32_t result;
    if (enabled==NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,9u);
    gamepkg_port_put_u32(request+4,0u);
    result=gamepkg_port_call(GAMEPKG_PORT_TICK_WINDOW_CONTROL,request,8,reply,4);
    if (result<0) return result;
    if (result!=4) return GAMEPKG_PORT_FAILED;
    if (gamepkg_port_get_u32(reply)==0u) return GAMEPKG_PORT_DENIED;
    gamepkg_port_put_u32(request+4,1u);
    result=gamepkg_port_call(GAMEPKG_PORT_TICK_WINDOW_CONTROL,request,8,reply,4);
    if (result<0) return result;
    if (result!=4 || gamepkg_port_get_u32(reply)>1u) return GAMEPKG_PORT_FAILED;
    *enabled=gamepkg_port_get_u32(reply);
    return 4;
}
static inline int32_t gamepkg_window_set_vsync(uint32_t enabled) {
    uint8_t request[8],reply[4];
    int32_t result;
    if (enabled>1u) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,10u);
    gamepkg_port_put_u32(request+4,enabled);
    result=gamepkg_port_call(GAMEPKG_PORT_TICK_WINDOW_CONTROL,request,8,reply,4);
    if (result<0) return result;
    if (result!=4 || gamepkg_port_get_u32(reply)>1u) return GAMEPKG_PORT_FAILED;
    return gamepkg_port_get_u32(reply)!=0u ? 0 : GAMEPKG_PORT_DENIED;
}
/* Vendor-neutral presentation mode from window_control operations 11/12.
 * Adaptive requests variable-refresh-compatible presentation without naming a
 * display vendor or driver. */
static inline int32_t gamepkg_window_presentation_mode(uint32_t *mode) {
    uint8_t request[8],reply[4];
    int32_t result;
    uint32_t available,value;
    if (mode==NULL) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,11u);
    gamepkg_port_put_u32(request+4,0u);
    result=gamepkg_port_call(GAMEPKG_PORT_TICK_WINDOW_CONTROL,request,8,reply,4);
    if (result<0) return result;
    if (result!=4 || gamepkg_port_get_u32(reply)>1u) return GAMEPKG_PORT_FAILED;
    available=gamepkg_port_get_u32(reply);
    if (available==0u) return GAMEPKG_PORT_DENIED;
    for (value=0u;value<=2u;value++) {
        gamepkg_port_put_u32(request+4,value+1u);
        result=gamepkg_port_call(GAMEPKG_PORT_TICK_WINDOW_CONTROL,request,8,reply,4);
        if (result<0) return result;
        if (result!=4 || gamepkg_port_get_u32(reply)>1u) return GAMEPKG_PORT_FAILED;
        if (gamepkg_port_get_u32(reply)!=0u) { *mode=value; return 4; }
    }
    return GAMEPKG_PORT_FAILED;
}
static inline int32_t gamepkg_window_set_presentation_mode(uint32_t mode) {
    uint8_t request[8],reply[4];
    int32_t result;
    if (mode>GAMEPKG_PORT_PRESENTATION_UNCAPPED) return GAMEPKG_PORT_INVALID;
    gamepkg_port_put_u32(request,12u);
    gamepkg_port_put_u32(request+4,mode);
    result=gamepkg_port_call(GAMEPKG_PORT_TICK_WINDOW_CONTROL,request,8,reply,4);
    if (result<0) return result;
    if (result!=4 || gamepkg_port_get_u32(reply)>1u) return GAMEPKG_PORT_FAILED;
    return gamepkg_port_get_u32(reply)!=0u ? 0 : GAMEPKG_PORT_DENIED;
}
#endif
