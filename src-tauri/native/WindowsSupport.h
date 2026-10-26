// Shared UTF conversion and JSON escaping helpers for the Windows native bridge.
#pragma once
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <cstdlib>
#include <cstring>
#include <string>

inline std::string oris_utf8(const std::wstring &value) {
    if (value.empty())
        return {};
    int size = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, value.data(),
                                   static_cast<int>(value.size()), nullptr, 0,
                                   nullptr, nullptr);
    if (size <= 0)
        return {};
    std::string result(size, '\0');
    WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, value.data(),
                        static_cast<int>(value.size()), result.data(), size,
                        nullptr, nullptr);
    return result;
}
inline std::wstring oris_utf16(const char *value) {
    if (!value || !*value)
        return {};
    int size = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, value, -1,
                                   nullptr, 0);
    if (size <= 0)
        return {};
    std::wstring result(size, L'\0');
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, value, -1, result.data(),
                        size);
    result.pop_back();
    return result;
}
inline std::string oris_json_string(const std::string &value) {
    const char *hex = "0123456789abcdef";
    std::string result = "\"";
    for (unsigned char byte : value) {
        if (byte == '\\' || byte == '"') {
            result += '\\';
            result += byte;
        } else if (byte < 0x20) {
            result += "\\u00";
            result += hex[byte >> 4];
            result += hex[byte & 15];
        } else
            result += byte;
    }
    return result + '"';
}
inline char *oris_copy_json(const std::string &value) {
    auto result = static_cast<char *>(std::malloc(value.size() + 1));
    if (result)
        std::memcpy(result, value.c_str(), value.size() + 1);
    return result;
}
