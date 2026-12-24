// Work that goes on when the user leaves the app (crates/app/src/background.rs).
//
// iOS 26 has a task for this: begun by the user's action in the app, shown by the system with its
// progress and a way to stop it. The system may end it at any time; its expiration handler is also
// what the user's Stop calls. Older systems give an app about half a minute.
#import <BackgroundTasks/BackgroundTasks.h>
#import <UIKit/UIKit.h>
#import <UserNotifications/UserNotifications.h>

#include <stdint.h>

// Defined in Rust (crates/app/src/background.rs).
extern "C" void reframe_background_stopped(bool bySystem);

namespace {

// Listed with a wildcard in Info.plist (BGTaskSchedulerPermittedIdentifiers).
NSString *const TaskPrefix = @"surf.reframe.work.";

// Only touched on the main thread.
bool wanted = false;
NSString *title = @"";
int percent = -1;
BGTask *task API_AVAILABLE(ios(13.0)) = nil;
NSString *submitted = nil;
UIBackgroundTaskIdentifier grace = UIBackgroundTaskInvalid;

void showProgress() API_AVAILABLE(ios(26.0))
{
    BGContinuedProcessingTask *work = (BGContinuedProcessingTask *)task;
    NSString *detail = percent < 0 ? @"Working" : [NSString stringWithFormat:@"%d %%", percent];
    [work updateTitle:title subtitle:detail];
    work.progress.totalUnitCount = 100;
    // Unknown stays at the start: it must never look finished early.
    work.progress.completedUnitCount = MAX(percent, 0);
}

void endGrace()
{
    if (grace == UIBackgroundTaskInvalid)
        return;
    [UIApplication.sharedApplication endBackgroundTask:grace];
    grace = UIBackgroundTaskInvalid;
}

void beginGrace()
{
    if (grace != UIBackgroundTaskInvalid)
        return;
    grace = [UIApplication.sharedApplication beginBackgroundTaskWithName:@"work" expirationHandler:^{
        // With a task of its own the work goes on without this.
        if (!task)
            reframe_background_stopped(true);
        endGrace();
    }];
}

void beginTask() API_AVAILABLE(ios(26.0))
{
    // An identifier can be registered once in the life of a process.
    NSString *name = [TaskPrefix stringByAppendingString:NSUUID.UUID.UUIDString];
    BGTaskScheduler *scheduler = BGTaskScheduler.sharedScheduler;
    const BOOL known = [scheduler registerForTaskWithIdentifier:name
                                                     usingQueue:dispatch_get_main_queue()
                                                  launchHandler:^(BGTask *begun) {
        if (!wanted || ![submitted isEqualToString:name]) {
            [begun setTaskCompletedWithSuccess:YES];
            return;
        }
        task = begun;
        begun.expirationHandler = ^{
            dispatch_async(dispatch_get_main_queue(), ^{
                reframe_background_stopped(true);
            });
        };
        showProgress();
    }];
    if (!known)
        return;
    BGContinuedProcessingTaskRequest *request =
        [[BGContinuedProcessingTaskRequest alloc] initWithIdentifier:name title:title subtitle:@"Working"];
    submitted = name;
    // If it is refused, the half minute is what there is.
    if (![scheduler submitTaskRequest:request error:nil])
        submitted = nil;
}

void askForNotifications()
{
    // Asks once; the system remembers the answer.
    const UNAuthorizationOptions options = UNAuthorizationOptionAlert | UNAuthorizationOptionSound;
    [UNUserNotificationCenter.currentNotificationCenter
        requestAuthorizationWithOptions:options
                      completionHandler:^(BOOL, NSError *) {}];
}

} // namespace

extern "C" void reframe_background_show(const char *words, int32_t, int32_t newPercent)
{
    NSString *newTitle = @(words);
    dispatch_async(dispatch_get_main_queue(), ^{
        title = newTitle;
        percent = newPercent;
        if (wanted) {
            if (@available(iOS 26.0, *)) {
                if (task)
                    showProgress();
            }
            return;
        }
        wanted = true;
        askForNotifications();
        beginGrace();
        if (@available(iOS 26.0, *))
            beginTask();
    });
}

extern "C" void reframe_background_tell(const char *words)
{
    NSString *text = @(words);
    dispatch_async(dispatch_get_main_queue(), ^{
        if (UIApplication.sharedApplication.applicationState == UIApplicationStateActive)
            return;
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        content.title = text;
        content.sound = UNNotificationSound.defaultSound;
        UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:@"news"
                                                                              content:content
                                                                              trigger:nil];
        [UNUserNotificationCenter.currentNotificationCenter addNotificationRequest:request
                                                             withCompletionHandler:nil];
    });
}

extern "C" void reframe_background_end()
{
    dispatch_async(dispatch_get_main_queue(), ^{
        wanted = false;
        if (@available(iOS 26.0, *)) {
            if (task) {
                BGContinuedProcessingTask *work = (BGContinuedProcessingTask *)task;
                work.progress.completedUnitCount = work.progress.totalUnitCount;
                [task setTaskCompletedWithSuccess:YES];
                task = nil;
            } else if (submitted) {
                [BGTaskScheduler.sharedScheduler cancelTaskRequestWithIdentifier:submitted];
            }
            submitted = nil;
        }
        endGrace();
    });
}
