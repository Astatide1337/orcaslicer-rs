// ring includes this SDK header even for its freestanding C objects.
// Only used by the Linux cross-check. Derive both flags from Clang's target.
#if !defined(__APPLE__) || !__is_target_os(macos)
#error Expected a macOS target
#endif
#ifndef TARGET_OS_OSX
#define TARGET_OS_OSX __is_target_os(macos)
#endif
#ifndef TARGET_OS_IPHONE
#define TARGET_OS_IPHONE __is_target_os(ios)
#endif
