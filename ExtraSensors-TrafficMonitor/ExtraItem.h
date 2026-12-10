#pragma once

#include <string>
#include "PluginInterface.h"
#include "Readings.h"

namespace ExtraSensors
{
    enum class ItemKind
    {
        CpuPower,
        GpuPower,
        VramPercent,
        VramText,
        RamTemp
    };

    struct TmState
    {
        bool is_taskbar{};
        bool space_main{};
        bool space_taskbar{};

        bool UseSpace() const
        {
            return is_taskbar ? space_taskbar : space_main;
        }
    };

    extern TmState g_tm;

    class CExtraItem : public IPluginItem
    {
    public:
        CExtraItem(ItemKind kind, const wchar_t* id, const wchar_t* name, const wchar_t* label, const wchar_t* sample_number, const wchar_t* unit);

        const wchar_t* GetItemName() const override;
        const wchar_t* GetItemId() const override;
        const wchar_t* GetItemLableText() const override;
        const wchar_t* GetItemValueText() const override;
        const wchar_t* GetItemValueSampleText() const override;
        int IsDrawResourceUsageGraph() const override;
        float GetResourceUsageGraphValue() const override;

        void Update(const Readings& readings);

    private:
        std::wstring Compose(const std::wstring& number) const;

        ItemKind m_kind;
        std::wstring m_id;
        std::wstring m_name;
        std::wstring m_label;
        std::wstring m_sample_number;
        std::wstring m_unit;
        std::wstring m_number;
        bool m_ok{};
        float m_graph{};
        bool m_has_graph{};
        mutable std::wstring m_text;
    };
}
