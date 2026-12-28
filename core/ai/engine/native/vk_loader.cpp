// The system's Vulkan loader, opened when the engine first looks for a GPU
// (docs/design/dictation.md, Dependencies: "at run time"): the app is not
// linked against it, so a computer without Vulkan starts the app all the same
// and its models run on the processor. ggml's Vulkan backend names exactly
// these three functions; everything else it asks vkGetInstanceProcAddr for.
#include <dlfcn.h>
#include <vulkan/vulkan_core.h>

typedef PFN_vkVoidFunction (VKAPI_PTR * Find)(VkInstance, const char *);

static void * library() {
    static void * lib = dlopen("libvulkan.so.1", RTLD_NOW | RTLD_LOCAL);
    return lib;
}

// with no loader every call says so, and ggml goes on without a GPU
static VKAPI_ATTR VkResult VKAPI_CALL none() { return VK_ERROR_INCOMPATIBLE_DRIVER; }

extern "C" VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL vkGetInstanceProcAddr(VkInstance instance, const char * name) {
    static Find find = library() ? reinterpret_cast<Find>(dlsym(library(), "vkGetInstanceProcAddr")) : nullptr;
    return find ? find(instance, name) : reinterpret_cast<PFN_vkVoidFunction>(none);
}

// only ever reached with a device, so with a loader
extern "C" VKAPI_ATTR void VKAPI_CALL vkCmdCopyBuffer(VkCommandBuffer c, VkBuffer from, VkBuffer to, uint32_t n, const VkBufferCopy * r) {
    static auto f = reinterpret_cast<PFN_vkCmdCopyBuffer>(dlsym(library(), "vkCmdCopyBuffer"));
    f(c, from, to, n, r);
}

extern "C" VKAPI_ATTR void VKAPI_CALL vkGetPhysicalDeviceFeatures2(VkPhysicalDevice d, VkPhysicalDeviceFeatures2 * out) {
    static auto f = reinterpret_cast<PFN_vkGetPhysicalDeviceFeatures2>(dlsym(library(), "vkGetPhysicalDeviceFeatures2"));
    f(d, out);
}
