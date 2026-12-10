#include <cstdio>
#include <cstring>
#include <string>
#include "ExtraSensors.h"
#include "Backend.h"

namespace ExtraSensors { extern Readings g_next; extern bool g_refresh_ok; }

static int failures = 0;
static void expect(const std::wstring& got, const std::wstring& want, const char* what)
{
    bool ok = got == want;
    if (!ok) failures++;
    std::printf("%s %-34s got=[", ok ? "PASS" : "FAIL", what);
    for (wchar_t c : got) std::printf(c < 128 ? "%c" : "\\u%04X", (unsigned)c);
    std::printf("]\n");
}
static void expectf(float got, float want, const char* what)
{
    bool ok = got > want - 0.001f && got < want + 0.001f;
    if (!ok) failures++;
    std::printf("%s %-34s got=%.3f want=%.3f\n", ok ? "PASS" : "FAIL", what, got, want);
}

int main()
{
    using namespace ExtraSensors;
    ITMPlugin* p = TMPluginGetInstance();
    expect(p == TMPluginGetInstance() ? L"same" : L"different", L"same", "singleton");
    expectf((float)p->GetAPIVersion(), 7, "api version");

    int n = 0; while (p->GetItem(n)) n++;
    expectf((float)n, 5, "item count");
    expect(p->GetItem(-1) == nullptr && p->GetItem(5) == nullptr ? L"null" : L"notnull", L"null", "out-of-range -> null");

    std::wstring ids;
    for (int i = 0; i < n; i++) { ids += p->GetItem(i)->GetItemId(); ids += L";"; }
    expect(ids, L"ExtraSensors_CpuPower;ExtraSensors_GpuPower;ExtraSensors_VramPercent;ExtraSensors_VramText;ExtraSensors_RamTemp;", "unique ids");

    g_next = Readings();
    p->DataRequired();
    for (int i = 0; i < n; i++) expect(p->GetItem(i)->GetItemValueText(), L"--", "no data -> --");

    g_next.cpu_power_ok = true;  g_next.cpu_power = 45.26f;
    g_next.gpu_power_ok = true;  g_next.gpu_power = 212.04f;
    g_next.vram_ok = true; g_next.vram_used_mb = 4300.0f; g_next.vram_total_mb = 8192.0f; g_next.vram_percent = 4300.0f * 100.0f / 8192.0f;
    g_next.ram_temp_ok = true;   g_next.ram_temp = 43.6f;

    p->OnExtenedInfo(ITMPlugin::EI_DRAW_TASKBAR_WND, L"0");
    p->OnExtenedInfo(ITMPlugin::EI_MAIN_WND_SPERATE_WITH_SPACE, L"1");
    p->OnExtenedInfo(ITMPlugin::EI_TASKBAR_WND_SPERATE_WITH_SPACE, L"0");
    p->DataRequired();

    std::printf("-- main window (space ON)\n");
    expect(p->GetItem(0)->GetItemValueText(), L"45.3 W", "cpu power");
    expect(p->GetItem(1)->GetItemValueText(), L"212.0 W", "gpu power");
    expect(p->GetItem(2)->GetItemValueText(), L"52 %", "vram %");
    expect(p->GetItem(3)->GetItemValueText(), L"4.2/8.0 GB", "vram text");
    expect(p->GetItem(4)->GetItemValueText(), L"44 \u00B0C", "ram temp");
    expect(p->GetItem(3)->GetItemValueSampleText(), L"00.0/00.0 GB", "vram sample");

    std::printf("-- taskbar (space OFF)\n");
    p->OnExtenedInfo(ITMPlugin::EI_DRAW_TASKBAR_WND, L"1");
    expect(p->GetItem(0)->GetItemValueText(), L"45.3W", "cpu power");
    expect(p->GetItem(2)->GetItemValueText(), L"52%", "vram %");
    expect(p->GetItem(4)->GetItemValueText(), L"44\u00B0C", "ram temp");
    expect(p->GetItem(0)->GetItemValueSampleText(), L"000.0W", "cpu sample");

    std::printf("-- graph\n");
    expectf((float)p->GetItem(0)->IsDrawResourceUsageGraph(), 0, "cpu power: no graph");
    expectf((float)p->GetItem(2)->IsDrawResourceUsageGraph(), 1, "vram %: graph");
    expectf(p->GetItem(2)->GetResourceUsageGraphValue(), 0.5249f, "vram % graph value");
    g_next.ram_temp = 250.0f; p->DataRequired();
    expectf(p->GetItem(4)->GetResourceUsageGraphValue(), 1.0f, "graph clamped to 1.0");

    std::printf("-- partial data / failures\n");
    g_next = Readings(); g_next.cpu_power_ok = true; g_next.cpu_power = 10.0f;
    p->DataRequired();
    expect(p->GetItem(0)->GetItemValueText(), L"10.0W", "cpu ok");
    expect(p->GetItem(4)->GetItemValueText(), L"--", "ram temp missing -> --");
    expect(p->GetItem(4)->IsDrawResourceUsageGraph() ? L"graph" : L"none", L"graph", "ram graph flag stays");
    expectf(p->GetItem(4)->GetResourceUsageGraphValue(), 0.0f, "missing -> graph 0");
    g_refresh_ok = false; p->DataRequired();
    std::wstring tip = p->GetTooltipInfo();
    expect(tip.find(L"Sensor backend error: boom") == 0 ? L"has error" : L"no error", L"has error", "tooltip shows error");
    g_refresh_ok = true; p->DataRequired();
    tip = p->GetTooltipInfo();
    expect(tip.find(L"error") == std::wstring::npos ? L"clean" : L"stale", L"clean", "tooltip error cleared");

    std::printf("\n%s (%d failure(s))\n", failures ? "FAILED" : "ALL PASSED", failures);
    return failures ? 1 : 0;
}
