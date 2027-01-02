// A made-up USB dance pad for tests: 12 buttons, the L-TEK's USB numbers. Presses Left, Down,
// Up and Right in turn, about 9 times a second, for the seconds given, and prints when.
// macOS lets only root make one.
//   clang -framework IOKit -framework CoreFoundation fake-pad.c -o fake-pad && sudo ./fake-pad 20
#include <IOKit/hid/IOHIDKeys.h>
#include <IOKit/hidsystem/IOHIDUserDevice.h>
#include <mach/mach_time.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>

static const uint8_t DESC[] = {
    0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, // joystick
    0x05, 0x09, 0x19, 0x01, 0x29, 0x0C, 0x15, 0x00, 0x25, 0x01, // buttons 1 to 12
    0x75, 0x01, 0x95, 0x0C, 0x81, 0x02, //
    0x75, 0x04, 0x95, 0x01, 0x81, 0x03, // fill two bytes
    0xC0};

static void num(CFMutableDictionaryRef d, CFStringRef k, int v) {
    CFNumberRef n = CFNumberCreate(NULL, kCFNumberIntType, &v);
    CFDictionarySetValue(d, k, n);
    CFRelease(n);
}

int main(int argc, char **argv) {
    int seconds = argc > 1 ? atoi(argv[1]) : 20;
    CFMutableDictionaryRef d = CFDictionaryCreateMutable(
        NULL, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFDataRef desc = CFDataCreate(NULL, DESC, sizeof DESC);
    CFDictionarySetValue(d, CFSTR(kIOHIDReportDescriptorKey), desc);
    num(d, CFSTR(kIOHIDVendorIDKey), 0x03EB);
    num(d, CFSTR(kIOHIDProductIDKey), 0x8041);
    CFDictionarySetValue(d, CFSTR(kIOHIDProductKey), CFSTR("L-TEK Dance Pad PRO (made up)"));
    CFDictionarySetValue(d, CFSTR(kIOHIDTransportKey), CFSTR("USB"));
    IOHIDUserDeviceRef pad = IOHIDUserDeviceCreateWithProperties(NULL, d, 0);
    if (!pad) {
        fprintf(stderr, "macOS refused the made-up pad\n");
        return 1;
    }
    printf("made-up pad connected\n");
    fflush(stdout);
    static const int BUTTONS[] = {1, 4, 3, 2};
    // Not in step with the frames of a 60 Hz display.
    const int held = 41000, free_for = 72300;
    for (int i = 0; i < seconds * 1000 / 113; i++) {
        uint16_t bits = (uint16_t)(1 << (BUTTONS[i % 4] - 1));
        uint64_t at = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
        IOHIDUserDeviceHandleReportWithTimeStamp(pad, mach_absolute_time(), (uint8_t *)&bits, 2);
        printf("%llu %d\n", at, BUTTONS[i % 4]);
        fflush(stdout);
        usleep(held);
        bits = 0;
        IOHIDUserDeviceHandleReportWithTimeStamp(pad, mach_absolute_time(), (uint8_t *)&bits, 2);
        usleep(free_for);
    }
    return 0;
}
