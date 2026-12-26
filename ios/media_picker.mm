// The photo-library picker behind the editor's Import sheet (crates/app/src/media_picker.rs).
//
// PHPickerViewController runs out of process: the app sees only what the user chose and needs no
// photo-library permission or Info.plist usage string. A picked item is a handle, not a file, so each
// one is copied into <tmp>/reframe-imports/ and reported by path; the editor's `start_import`
// action then validates and copies it into the project. Files (documents) are Qt's own picker here.
#import <PhotosUI/PhotosUI.h>
#import <UIKit/UIKit.h>

#include <stddef.h>
#include <stdint.h>
#include <vector>

// Defined in Rust (crates/app/src/media_picker.rs).
extern "C" void reframe_media_picked(const char *const *paths, size_t count, int32_t failed);

namespace {

NSURL *stagingRoot()
{
    return [NSURL fileURLWithPath:[NSTemporaryDirectory() stringByAppendingPathComponent:@"reframe-imports"]
                      isDirectory:YES];
}

} // namespace

// Also for share.mm.
UIViewController *reframeTopViewController()
{
    UIWindow *window = nil;
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
        if (![scene isKindOfClass:UIWindowScene.class]
            || scene.activationState != UISceneActivationStateForegroundActive)
            continue;
        for (UIWindow *candidate in ((UIWindowScene *)scene).windows) {
            if (!window || candidate.isKeyWindow)
                window = candidate;
        }
        if (window)
            break;
    }
    UIViewController *top = window.rootViewController;
    while (top.presentedViewController)
        top = top.presentedViewController;
    return top;
}

namespace {

void report(NSArray<NSString *> *paths, int failed)
{
    std::vector<const char *> list;
    list.reserve(paths.count);
    for (NSString *path in paths)
        list.push_back(path.fileSystemRepresentation);
    reframe_media_picked(list.data(), list.size(), failed);
}

// Copies every picked item next to the others in a fresh directory, keeping the chosen order.
// `done` runs on the main queue once all copies finished.
void stage(NSArray<PHPickerResult *> *results, void (^done)(NSArray<NSString *> *, int))
{
    NSFileManager *files = NSFileManager.defaultManager;
    NSURL *directory = [stagingRoot() URLByAppendingPathComponent:NSUUID.UUID.UUIDString isDirectory:YES];
    NSMutableArray *staged = [NSMutableArray arrayWithCapacity:results.count];
    for (NSUInteger i = 0; i < results.count; ++i)
        [staged addObject:NSNull.null];
    NSObject *lock = [NSObject new];
    __block int failed = 0;
    dispatch_group_t group = dispatch_group_create();

    for (NSUInteger i = 0; i < results.count; ++i) {
        NSItemProvider *provider = results[i].itemProvider;
        NSString *type = [provider hasItemConformingToTypeIdentifier:@"public.movie"] ? @"public.movie"
                                                                                        : @"public.image";
        dispatch_group_enter(group);
        [provider loadFileRepresentationForTypeIdentifier:type
                                        completionHandler:^(NSURL *url, NSError *) {
            // The system deletes `url` when this handler returns, so the copy happens here.
            NSString *path = nil;
            if (url) {
                NSURL *itemDirectory = [directory URLByAppendingPathComponent:[NSString stringWithFormat:@"%lu", (unsigned long)i]
                                                                  isDirectory:YES];
                NSURL *target = [itemDirectory URLByAppendingPathComponent:url.lastPathComponent];
                if ([files createDirectoryAtURL:itemDirectory withIntermediateDirectories:YES attributes:nil error:nil]
                    && [files copyItemAtURL:url toURL:target error:nil])
                    path = target.path;
            }
            @synchronized(lock) {
                if (path)
                    staged[i] = path;
                else
                    failed += 1;
            }
            dispatch_group_leave(group);
        }];
    }

    dispatch_group_notify(group, dispatch_get_main_queue(), ^{
        NSMutableArray<NSString *> *paths = [NSMutableArray arrayWithCapacity:staged.count];
        for (id entry in staged) {
            if ([entry isKindOfClass:NSString.class])
                [paths addObject:entry];
        }
        done(paths, failed);
    });
}

} // namespace

@interface ReframePhotoPicker : NSObject <PHPickerViewControllerDelegate>
@end

static ReframePhotoPicker *activePicker = nil;

@implementation ReframePhotoPicker

- (void)picker:(PHPickerViewController *)picker didFinishPicking:(NSArray<PHPickerResult *> *)results
{
    [picker dismissViewControllerAnimated:YES completion:nil];
    stage(results, ^(NSArray<NSString *> *paths, int failed) {
        activePicker = nil;
        report(paths, failed);
    });
}

@end

static bool presentPhotoPicker()
{
    if (activePicker)
        return true;
    UIViewController *top = reframeTopViewController();
    if (!top)
        return false;

    [NSFileManager.defaultManager removeItemAtURL:stagingRoot() error:nil];
    PHPickerConfiguration *configuration = [[PHPickerConfiguration alloc] init];
    configuration.selectionLimit = 0;
    configuration.selection = PHPickerConfigurationSelectionOrdered;
    configuration.filter = [PHPickerFilter anyFilterMatchingSubfilters:@[ PHPickerFilter.imagesFilter,
                                                                          PHPickerFilter.videosFilter ]];
    // Original files: editing starts from the camera's own format, not a transcode.
    configuration.preferredAssetRepresentationMode = PHPickerConfigurationAssetRepresentationModeCurrent;

    PHPickerViewController *picker = [[PHPickerViewController alloc] initWithConfiguration:configuration];
    activePicker = [[ReframePhotoPicker alloc] init];
    picker.delegate = activePicker;
    [top presentViewController:picker animated:YES completion:nil];
    return true;
}

// kind 0 is the photo library; 1 (files) is handled by Qt's document picker.
extern "C" bool reframe_pick_media(int32_t kind)
{
    if (kind != 0)
        return false;
    if (NSThread.isMainThread)
        return presentPhotoPicker();
    __block bool presented = false;
    dispatch_sync(dispatch_get_main_queue(), ^{ presented = presentPhotoPicker(); });
    return presented;
}
