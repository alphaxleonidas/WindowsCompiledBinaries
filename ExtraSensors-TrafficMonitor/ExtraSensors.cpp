#include "stdafx.h"
#include "ExtraSensors.h"
#include "Backend.h"

namespace ExtraSensors
{
    CExtraSensors* CExtraSensors::GetInstance()
    {
        static CExtraSensors* instance = nullptr;
        if (instance == nullptr)
            instance = new CExtraSensors();
        return instance;
    }

    CExtraSensors::CExtraSensors()
    {
        std::wstring error;
        if (!BackendOpen(error))
            m_error = error;

        m_items.reserve(5);
        m_items.emplace_back(ItemKind::CpuPower, L"ExtraSensors_CpuPower", L"CPU Power", L"CPU Pwr", L"000.0", L"W");
        m_items.emplace_back(ItemKind::GpuPower, L"ExtraSensors_GpuPower", L"GPU Power", L"GPU Pwr", L"000.0", L"W");
        m_items.emplace_back(ItemKind::VramPercent, L"ExtraSensors_VramPercent", L"GPU VRAM Usage (%)", L"VRAM", L"100", L"%");
        m_items.emplace_back(ItemKind::VramText, L"ExtraSensors_VramText", L"GPU VRAM Usage (Used/Total)", L"VRAM", L"00.0/00.0", L"GB");
        m_items.emplace_back(ItemKind::RamTemp, L"ExtraSensors_RamTemp", L"RAM Temperature", L"RAM Tmp", L"00", L"\u00B0C");
    }

    int CExtraSensors::GetAPIVersion() const
    {
        return 7;
    }

    IPluginItem* CExtraSensors::GetItem(int index)
    {
        if (index >= 0 && index < static_cast<int>(m_items.size()))
            return &m_items[index];
        return nullptr;
    }

    void CExtraSensors::DataRequired()
    {
        Readings readings;
        std::wstring error;
        if (BackendRefresh(readings, error))
            m_error.clear();
        else
            m_error = error;

        for (auto& item : m_items)
            item.Update(readings);
    }

    const wchar_t* CExtraSensors::GetInfo(PluginInfoIndex index)
    {
        switch (index)
        {
        case TMI_NAME:
            return L"Extra Sensors";
        case TMI_DESCRIPTION:
            return L"CPU power, GPU power, GPU VRAM usage and RAM temperature (LibreHardwareMonitor).";
        case TMI_AUTHOR:
            return L"";
        case TMI_COPYRIGHT:
            return L"";
        case TMI_VERSION:
            return L"1.0.0";
        case TMI_URL:
            return L"";
        default:
            break;
        }
        return L"";
    }

    const wchar_t* CExtraSensors::GetTooltipInfo()
    {
        m_tooltip.clear();
        if (!m_error.empty())
        {
            m_tooltip += L"Sensor backend error: ";
            m_tooltip += m_error;
            m_tooltip += L"\r\n";
        }
        for (size_t i = 0; i < m_items.size(); i++)
        {
            if (i > 0)
                m_tooltip += L"\r\n";
            m_tooltip += m_items[i].GetItemName();
            m_tooltip += L": ";
            m_tooltip += m_items[i].GetItemValueText();
        }
        return m_tooltip.c_str();
    }

    static bool ParseFlag(const wchar_t* data)
    {
        return data != nullptr && std::wcstol(data, nullptr, 10) != 0;
    }

    void CExtraSensors::OnExtenedInfo(ExtendedInfoIndex index, const wchar_t* data)
    {
        switch (index)
        {
        case EI_DRAW_TASKBAR_WND:
            g_tm.is_taskbar = ParseFlag(data);
            break;
        case EI_MAIN_WND_SPERATE_WITH_SPACE:
            g_tm.space_main = ParseFlag(data);
            break;
        case EI_TASKBAR_WND_SPERATE_WITH_SPACE:
            g_tm.space_taskbar = ParseFlag(data);
            break;
        default:
            break;
        }
    }
}

ITMPlugin* TMPluginGetInstance()
{
    return ExtraSensors::CExtraSensors::GetInstance();
}
