#pragma once

#include <string>
#include "Readings.h"

namespace ExtraSensors
{
    bool BackendOpen(std::wstring& error);
    bool BackendRefresh(Readings& readings, std::wstring& error);
}
