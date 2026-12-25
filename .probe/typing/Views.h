#import <UIKit/UIKit.h>
/// Logs iOS's own views for a corrected word as they come and go, and all that a finger lands on.
void views_watch(void (^say)(NSString *line));
