// Single-threaded oracle only. Clipper's class-specific new/delete call these.
#include <cstdlib>
using std::malloc;
using std::free;
#define scalable_malloc malloc
#define scalable_free free
