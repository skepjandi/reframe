// How a finished export leaves the app (crates/app/src/share.rs): the share sheet, and Photos.
#import <Photos/Photos.h>
#import <UIKit/UIKit.h>

#include <stddef.h>
#include <stdint.h>

// Defined in Rust (crates/app/src/share.rs).
extern "C" void reframe_files_kept(const char *place, int32_t failed);
// Defined in media_picker.mm.
UIViewController *reframeTopViewController();

namespace {

NSArray<NSURL *> *urls(const char *const *paths, size_t count)
{
    NSMutableArray<NSURL *> *list = [NSMutableArray arrayWithCapacity:count];
    for (size_t i = 0; i < count; ++i)
        [list addObject:[NSURL fileURLWithFileSystemRepresentation:paths[i] isDirectory:NO relativeToURL:nil]];
    return list;
}

bool isPicture(NSURL *url)
{
    return [@[ @"jpg", @"jpeg", @"png", @"gif", @"heic" ] containsObject:url.pathExtension.lowercaseString];
}

bool isVideo(NSURL *url)
{
    return [@[ @"mp4", @"mov", @"m4v" ] containsObject:url.pathExtension.lowercaseString];
}

} // namespace

extern "C" bool reframe_share_files(const char *const *paths, size_t count)
{
    NSArray<NSURL *> *files = urls(paths, count);
    dispatch_async(dispatch_get_main_queue(), ^{
        UIViewController *top = reframeTopViewController();
        if (!top)
            return;
        UIActivityViewController *sheet = [[UIActivityViewController alloc] initWithActivityItems:files
                                                                           applicationActivities:nil];
        // On an iPad the sheet is a popover and has to point at something.
        UIView *view = top.view;
        sheet.popoverPresentationController.sourceView = view;
        sheet.popoverPresentationController.sourceRect = CGRectMake(CGRectGetMidX(view.bounds), CGRectGetMaxY(view.bounds) - 1, 1, 1);
        [top presentViewController:sheet animated:YES completion:nil];
    });
    return true;
}

// Photos asks the user once whether the app may add to it; it cannot read anything there. What Photos does not
// take, sound for example, is left out. Always answers.
extern "C" bool reframe_keep_files(const char *const *paths, size_t count)
{
    NSMutableArray<NSURL *> *files = [NSMutableArray array];
    for (NSURL *url in urls(paths, count)) {
        if (isPicture(url) || isVideo(url))
            [files addObject:url];
    }
    if (files.count == 0)
        return false;
    [PHPhotoLibrary requestAuthorizationForAccessLevel:PHAccessLevelAddOnly handler:^(PHAuthorizationStatus status) {
        if (status != PHAuthorizationStatusAuthorized && status != PHAuthorizationStatusLimited) {
            reframe_files_kept(nullptr, static_cast<int32_t>(files.count));
            return;
        }
        [PHPhotoLibrary.sharedPhotoLibrary performChanges:^{
            for (NSURL *url in files) {
                if (isVideo(url))
                    [PHAssetChangeRequest creationRequestForAssetFromVideoAtFileURL:url];
                else
                    [PHAssetChangeRequest creationRequestForAssetFromImageAtFileURL:url];
            }
        } completionHandler:^(BOOL done, NSError *) {
            reframe_files_kept(nullptr, done ? 0 : static_cast<int32_t>(files.count));
        }];
    }];
    return true;
}
