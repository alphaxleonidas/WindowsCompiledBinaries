#include "Backend.h"
namespace ExtraSensors
{
    Readings g_next;
    bool g_open_ok = true;
    bool g_refresh_ok = true;
    bool BackendOpen(std::wstring& error) { if (!g_open_ok) error = L"driver failed"; return g_open_ok; }
    bool BackendRefresh(Readings& r, std::wstring& error) { r = g_next; if (!g_refresh_ok) { error = L"boom"; return false; } return true; }
}
