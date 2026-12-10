#pragma once

#include <string>
#include <vector>
#include "PluginInterface.h"
#include "ExtraItem.h"

namespace ExtraSensors
{
    class CExtraSensors : public ITMPlugin
    {
    public:
        static CExtraSensors* GetInstance();

        int GetAPIVersion() const override;
        IPluginItem* GetItem(int index) override;
        void DataRequired() override;
        const wchar_t* GetInfo(PluginInfoIndex index) override;
        const wchar_t* GetTooltipInfo() override;
        void OnExtenedInfo(ExtendedInfoIndex index, const wchar_t* data) override;

    private:
        CExtraSensors();

        std::vector<CExtraItem> m_items;
        std::wstring m_error;
        std::wstring m_tooltip;
    };
}

#ifdef __cplusplus
extern "C" {
#endif
    __declspec(dllexport) ITMPlugin* TMPluginGetInstance();
#ifdef __cplusplus
}
#endif
