#import <AppKit/AppKit.h>

@interface KSQuitGuard : NSObject
@end

@implementation KSQuitGuard
+ (void)load {
    [NSNotificationCenter.defaultCenter addObserver:self
        selector:@selector(install:)
        name:NSApplicationDidFinishLaunchingNotification object:nil];
}

+ (void)install:(NSNotification *)notification {
    for (NSMenuItem *item in NSApp.mainMenu.itemArray.firstObject.submenu.itemArray) {
        if (item.action == @selector(terminate:)) {
            item.target = self;
            item.action = @selector(requestQuit:);
        }
    }
    [NSAppleEventManager.sharedAppleEventManager setEventHandler:self
        andSelector:@selector(quit:reply:)
        forEventClass:kCoreEventClass andEventID:kAEQuitApplication];
}

+ (void)quit:(NSAppleEventDescriptor *)event reply:(NSAppleEventDescriptor *)reply {
    if (reply.descriptorType != typeNull) {
        [reply setParamDescriptor:[NSAppleEventDescriptor descriptorWithInt32:userCanceledErr]
            forKeyword:keyErrorNumber];
    }
    [self requestQuit:nil];
}

+ (void)requestQuit:(id)sender {
    for (NSWindow *window in NSApp.windows) {
        if (window.canBecomeMainWindow && ![window isKindOfClass:NSPanel.class]) {
            NSWindow *sheet = window.attachedSheet;
            if ([sheet isKindOfClass:NSSavePanel.class]) {
                [(NSSavePanel *)sheet cancel:nil];
            }
            id<NSWindowDelegate> delegate = window.delegate;
            if ([delegate respondsToSelector:@selector(windowShouldClose:)]) {
                [delegate windowShouldClose:window];
            }
            return;
        }
    }
}
@end
