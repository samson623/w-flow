#include <AudioToolbox/AudioToolbox.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    AudioQueueRef queue;
    FILE *file;
    atomic_bool stopping;
    atomic_int callback_error;
} VoiceFlowAudioQueue;

static void set_error(char *buffer, size_t capacity, const char *operation, OSStatus status) {
    if (buffer == NULL || capacity == 0) {
        return;
    }
    snprintf(buffer, capacity, "%s failed (OSStatus %d)", operation, (int)status);
}

static void input_callback(
    void *user_data,
    AudioQueueRef queue,
    AudioQueueBufferRef buffer,
    const AudioTimeStamp *start_time,
    UInt32 packet_count,
    const AudioStreamPacketDescription *packet_descriptions
) {
    (void)start_time;
    (void)packet_count;
    (void)packet_descriptions;
    VoiceFlowAudioQueue *capture = user_data;
    if (buffer->mAudioDataByteSize > 0 && atomic_load(&capture->callback_error) == 0) {
        size_t written = fwrite(buffer->mAudioData, 1, buffer->mAudioDataByteSize, capture->file);
        if (written != buffer->mAudioDataByteSize) {
            atomic_store(&capture->callback_error, -1);
        }
    }
    if (!atomic_load(&capture->stopping) && atomic_load(&capture->callback_error) == 0) {
        OSStatus status = AudioQueueEnqueueBuffer(queue, buffer, 0, NULL);
        if (status != noErr) {
            atomic_store(&capture->callback_error, status);
        }
    }
}

void *voiceflow_audio_queue_start(const char *path, char *error, size_t error_capacity) {
    VoiceFlowAudioQueue *capture = calloc(1, sizeof(VoiceFlowAudioQueue));
    if (capture == NULL) {
        set_error(error, error_capacity, "allocate capture state", -1);
        return NULL;
    }
    capture->file = fopen(path, "wb");
    if (capture->file == NULL) {
        set_error(error, error_capacity, "open recovery artifact", -1);
        free(capture);
        return NULL;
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

    OSStatus status = AudioQueueNewInput(
        &format,
        input_callback,
        capture,
        NULL,
        kCFRunLoopCommonModes,
        0,
        &capture->queue
    );
    if (status != noErr) {
        set_error(error, error_capacity, "AudioQueueNewInput", status);
        fclose(capture->file);
        free(capture);
        return NULL;
    }

    const UInt32 buffer_size = 9600;
    for (int index = 0; index < 3; index++) {
        AudioQueueBufferRef buffer = NULL;
        status = AudioQueueAllocateBuffer(capture->queue, buffer_size, &buffer);
        if (status == noErr) {
            status = AudioQueueEnqueueBuffer(capture->queue, buffer, 0, NULL);
        }
        if (status != noErr) {
            set_error(error, error_capacity, "prepare AudioQueue buffer", status);
            AudioQueueDispose(capture->queue, true);
            fclose(capture->file);
            free(capture);
            return NULL;
        }
    }

    status = AudioQueueStart(capture->queue, NULL);
    if (status != noErr) {
        set_error(error, error_capacity, "AudioQueueStart", status);
        AudioQueueDispose(capture->queue, true);
        fclose(capture->file);
        free(capture);
        return NULL;
    }
    return capture;
}

int voiceflow_audio_queue_stop(void *opaque_capture, char *error, size_t error_capacity) {
    VoiceFlowAudioQueue *capture = opaque_capture;
    if (capture == NULL) {
        set_error(error, error_capacity, "stop missing capture", -1);
        return -1;
    }
    atomic_store(&capture->stopping, true);
    OSStatus status = AudioQueueStop(capture->queue, true);
    OSStatus dispose_status = AudioQueueDispose(capture->queue, true);
    int flush_status = fflush(capture->file);
    int close_status = fclose(capture->file);
    int callback_status = atomic_load(&capture->callback_error);
    free(capture);

    if (status != noErr) {
        set_error(error, error_capacity, "AudioQueueStop", status);
        return status;
    }
    if (dispose_status != noErr) {
        set_error(error, error_capacity, "AudioQueueDispose", dispose_status);
        return dispose_status;
    }
    if (callback_status != 0 || flush_status != 0 || close_status != 0) {
        set_error(error, error_capacity, "write recovery artifact", callback_status);
        return callback_status == 0 ? -1 : callback_status;
    }
    return 0;
}
