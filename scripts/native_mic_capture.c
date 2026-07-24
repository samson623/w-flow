#include <AudioToolbox/AudioToolbox.h>
#include <CoreFoundation/CoreFoundation.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    AudioQueueRef queue;
    AudioFileID file;
    SInt64 packet_index;
    bool stopping;
    OSStatus write_status;
} CaptureState;

static void capture_callback(
    void *user_data,
    AudioQueueRef queue,
    AudioQueueBufferRef buffer,
    const AudioTimeStamp *start_time,
    UInt32 packet_count,
    const AudioStreamPacketDescription *packet_descriptions
) {
    (void)start_time;
    CaptureState *state = user_data;
    if (packet_count > 0 && state->write_status == noErr) {
        state->write_status = AudioFileWritePackets(
            state->file,
            false,
            buffer->mAudioDataByteSize,
            packet_descriptions,
            state->packet_index,
            &packet_count,
            buffer->mAudioData
        );
        state->packet_index += packet_count;
    }
    if (!state->stopping && state->write_status == noErr) {
        AudioQueueEnqueueBuffer(queue, buffer, 0, NULL);
    }
}

static void fail(const char *operation, OSStatus status) {
    fprintf(stderr, "%s failed (OSStatus %d)\n", operation, (int)status);
    exit(1);
}

int main(int argc, const char *argv[]) {
    if (argc != 3) {
        fprintf(stderr, "usage: native_mic_capture <duration-seconds> <output.wav>\n");
        return 2;
    }
    double duration = strtod(argv[1], NULL);
    if (duration <= 0.0) {
        fprintf(stderr, "duration must be greater than zero\n");
        return 2;
    }

    AudioStreamBasicDescription format = {0};
    format.mSampleRate = 48000.0;
    format.mFormatID = kAudioFormatLinearPCM;
    format.mFormatFlags = kLinearPCMFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked;
    format.mBytesPerPacket = 2;
    format.mFramesPerPacket = 1;
    format.mBytesPerFrame = 2;
    format.mChannelsPerFrame = 1;
    format.mBitsPerChannel = 16;

    CFURLRef output_url = CFURLCreateFromFileSystemRepresentation(
        NULL,
        (const UInt8 *)argv[2],
        (CFIndex)strlen(argv[2]),
        false
    );
    if (output_url == NULL) {
        fprintf(stderr, "could not create output URL\n");
        return 1;
    }

    CaptureState state = {0};
    OSStatus status = AudioFileCreateWithURL(
        output_url,
        kAudioFileWAVEType,
        &format,
        kAudioFileFlags_EraseFile,
        &state.file
    );
    CFRelease(output_url);
    if (status != noErr) fail("AudioFileCreateWithURL", status);

    status = AudioQueueNewInput(
        &format,
        capture_callback,
        &state,
        NULL,
        kCFRunLoopCommonModes,
        0,
        &state.queue
    );
    if (status != noErr) fail("AudioQueueNewInput", status);

    const UInt32 buffer_size = 9600;
    for (int index = 0; index < 3; index++) {
        AudioQueueBufferRef buffer = NULL;
        status = AudioQueueAllocateBuffer(state.queue, buffer_size, &buffer);
        if (status != noErr) fail("AudioQueueAllocateBuffer", status);
        status = AudioQueueEnqueueBuffer(state.queue, buffer, 0, NULL);
        if (status != noErr) fail("AudioQueueEnqueueBuffer", status);
    }

    status = AudioQueueStart(state.queue, NULL);
    if (status != noErr) fail("AudioQueueStart", status);
    printf("NATIVE_CAPTURE_STARTED sample_rate=48000 channels=1 duration=%.1f\n", duration);
    fflush(stdout);
    CFRunLoopRunInMode(kCFRunLoopDefaultMode, duration, false);

    state.stopping = true;
    AudioQueueStop(state.queue, true);
    AudioQueueDispose(state.queue, true);
    AudioFileClose(state.file);
    if (state.write_status != noErr) fail("AudioFileWritePackets", state.write_status);
    printf("NATIVE_CAPTURE_COMPLETE path=%s packets=%lld\n", argv[2], state.packet_index);
    return 0;
}
