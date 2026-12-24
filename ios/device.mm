// How warm the phone is, whether it saves power, and when memory runs short (crates/app/src/device.rs).
#import <UIKit/UIKit.h>

#include <stdint.h>

// Defined in Rust (crates/app/src/device.rs).
extern "C" void reframe_device_strain(int32_t level);
extern "C" void reframe_device_memory_low();

namespace {

void report()
{
    NSProcessInfo *process = NSProcessInfo.processInfo;
    int32_t level = process.lowPowerModeEnabled ? 1 : 0;
    if (process.thermalState >= NSProcessInfoThermalStateSerious)
        level = 2;
    else if (process.thermalState == NSProcessInfoThermalStateFair)
        level = 1;
    reframe_device_strain(level);
}

} // namespace

// The observers live as long as the process.
extern "C" void reframe_device_watch()
{
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    for (NSNotificationName name in @[
             NSProcessInfoThermalStateDidChangeNotification, NSProcessInfoPowerStateDidChangeNotification
         ])
        [center addObserverForName:name object:nil queue:nil usingBlock:^(NSNotification *) { report(); }];
    for (NSNotificationName name in @[
             UIApplicationDidReceiveMemoryWarningNotification, UIApplicationDidEnterBackgroundNotification
         ])
        [center addObserverForName:name object:nil queue:nil usingBlock:^(NSNotification *) {
            reframe_device_memory_low();
        }];
    report();
}
