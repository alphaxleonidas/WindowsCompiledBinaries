#pragma once

namespace ExtraSensors
{
    struct Readings
    {
        bool cpu_power_ok{};
        float cpu_power{};
        bool gpu_power_ok{};
        float gpu_power{};
        bool vram_ok{};
        float vram_used_mb{};
        float vram_total_mb{};
        float vram_percent{};
        bool ram_temp_ok{};
        float ram_temp{};
    };
}
