#include "stdafx.h"
#include "ExtraItem.h"

namespace ExtraSensors
{
    TmState g_tm;

    static std::wstring Format(float value, int decimals)
    {
        wchar_t buffer[32];
        std::swprintf(buffer, 32, L"%.*f", decimals, static_cast<double>(value));
        return buffer;
    }

    static float Clamp01(float value)
    {
        if (value < 0.0f)
            return 0.0f;
        if (value > 1.0f)
            return 1.0f;
        return value;
    }

    CExtraItem::CExtraItem(ItemKind kind, const wchar_t* id, const wchar_t* name, const wchar_t* label, const wchar_t* sample_number, const wchar_t* unit)
        : m_kind(kind), m_id(id), m_name(name), m_label(label), m_sample_number(sample_number), m_unit(unit)
    {
        m_has_graph = (kind == ItemKind::VramPercent || kind == ItemKind::VramText || kind == ItemKind::RamTemp);
    }

    const wchar_t* CExtraItem::GetItemName() const
    {
        return m_name.c_str();
    }

    const wchar_t* CExtraItem::GetItemId() const
    {
        return m_id.c_str();
    }

    const wchar_t* CExtraItem::GetItemLableText() const
    {
        return m_label.c_str();
    }

    const wchar_t* CExtraItem::GetItemValueText() const
    {
        m_text = m_ok ? Compose(m_number) : std::wstring(L"--");
        return m_text.c_str();
    }

    const wchar_t* CExtraItem::GetItemValueSampleText() const
    {
        m_text = Compose(m_sample_number);
        return m_text.c_str();
    }

    int CExtraItem::IsDrawResourceUsageGraph() const
    {
        return m_has_graph ? 1 : 0;
    }

    float CExtraItem::GetResourceUsageGraphValue() const
    {
        return m_ok ? m_graph : 0.0f;
    }

    std::wstring CExtraItem::Compose(const std::wstring& number) const
    {
        std::wstring text = number;
        if (g_tm.UseSpace())
            text += L' ';
        text += m_unit;
        return text;
    }

    void CExtraItem::Update(const Readings& r)
    {
        bool ok = false;
        std::wstring number;
        float graph = 0.0f;

        switch (m_kind)
        {
        case ItemKind::CpuPower:
            ok = r.cpu_power_ok;
            if (ok)
                number = Format(r.cpu_power, 1);
            break;
        case ItemKind::GpuPower:
            ok = r.gpu_power_ok;
            if (ok)
                number = Format(r.gpu_power, 1);
            break;
        case ItemKind::VramPercent:
            ok = r.vram_ok;
            if (ok)
            {
                number = Format(r.vram_percent, 0);
                graph = r.vram_percent / 100.0f;
            }
            break;
        case ItemKind::VramText:
            ok = r.vram_ok;
            if (ok)
            {
                number = Format(r.vram_used_mb / 1024.0f, 1) + L"/" + Format(r.vram_total_mb / 1024.0f, 1);
                graph = r.vram_percent / 100.0f;
            }
            break;
        case ItemKind::RamTemp:
            ok = r.ram_temp_ok;
            if (ok)
            {
                number = Format(r.ram_temp, 0);
                graph = r.ram_temp / 100.0f;
            }
            break;
        }

        m_ok = ok;
        m_number = number;
        m_graph = Clamp01(graph);
    }
}
