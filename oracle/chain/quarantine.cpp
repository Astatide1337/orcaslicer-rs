// chain_lines uses a LineEnd pointer twice after erasing its map node.
// Keep storage intact until the end of each query, without editing upstream.
#include <cstddef>
#include <cstdlib>
extern "C" void __real__ZdlPvm(void *, std::size_t);
static thread_local bool hold;
struct Entry {
    void *p;
    std::size_t size;
    Entry *next;
};
static thread_local Entry *head;
extern "C" void __wrap__ZdlPvm(void *p, std::size_t size) {
    if (!hold)
        return __real__ZdlPvm(p, size);
    auto entry = static_cast<Entry *>(std::malloc(sizeof(Entry)));
    *entry = {p, size, head};
    head = entry;
}
void quarantine(bool enabled) {
    hold = enabled;
    while (head) {
        auto e = head;
        head = e->next;
        __real__ZdlPvm(e->p, e->size);
        std::free(e);
    }
}
