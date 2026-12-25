// Three Vulkan functions that ggml-vulkan calls by name (the rest it finds through the loader at run time), given here so that the
// program is not linked to the system's Vulkan loader: a computer without one starts all the same, finds no graphics card, and uses the
// processor. Each opens the loader the first time it is called.
#include <vulkan/vulkan.h>
#if defined(_WIN32)
#include <windows.h>
static void * open_loader() { return (void *) LoadLibraryA("vulkan-1.dll"); }
static void * find(void * h, const char * n) { return h ? (void *) GetProcAddress((HMODULE) h, n) : nullptr; }
#else
#include <dlfcn.h>
static void * open_loader() {
    void * h = dlopen("libvulkan.so.1", RTLD_NOW | RTLD_LOCAL);
    return h ? h : dlopen("libvulkan.so", RTLD_NOW | RTLD_LOCAL);
}
static void * find(void * h, const char * n) { return h ? dlsym(h, n) : nullptr; }
#endif

static void * loader() {
    static void * h = open_loader();
    return h;
}

extern "C" {

VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL vkGetInstanceProcAddr(VkInstance instance, const char * name) {
    auto f = (PFN_vkGetInstanceProcAddr) find(loader(), "vkGetInstanceProcAddr");
    return f ? f(instance, name) : nullptr;
}

VKAPI_ATTR void VKAPI_CALL vkGetPhysicalDeviceFeatures2(VkPhysicalDevice device, VkPhysicalDeviceFeatures2 * features) {
    auto f = (PFN_vkGetPhysicalDeviceFeatures2) find(loader(), "vkGetPhysicalDeviceFeatures2");
    if (f) f(device, features);
}

VKAPI_ATTR void VKAPI_CALL vkCmdCopyBuffer(VkCommandBuffer cmd, VkBuffer src, VkBuffer dst, uint32_t n, const VkBufferCopy * regions) {
    auto f = (PFN_vkCmdCopyBuffer) find(loader(), "vkCmdCopyBuffer");
    if (f) f(cmd, src, dst, n, regions);
}

}
