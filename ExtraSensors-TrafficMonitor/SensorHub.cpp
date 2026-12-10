#include "stdafx.h"
#include "Backend.h"
#include <msclr/marshal_cppstd.h>

using namespace System;
using namespace LibreHardwareMonitor::Hardware;

namespace ExtraSensors
{
    ref class UpdateVisitor : public IVisitor
    {
    public:
        virtual void VisitComputer(IComputer^ computer)
        {
            computer->Traverse(this);
        }

        virtual void VisitHardware(IHardware^ hardware)
        {
            hardware->Update();
            for each (IHardware^ sub in hardware->SubHardware)
            {
                sub->Accept(this);
            }
        }

        virtual void VisitSensor(ISensor^ sensor)
        {
        }

        virtual void VisitParameter(IParameter^ parameter)
        {
        }
    };

    ref class Hub abstract sealed
    {
    public:
        static Computer^ computer;
        static UpdateVisitor^ visitor;
    };

    const int AnyType = -1;

    static bool Usable(ISensor^ sensor)
    {
        return sensor->Value.HasValue && !Single::IsNaN(sensor->Value.Value);
    }

    static ISensor^ FindSensor(IHardware^ hardware, int type, array<String^>^ names)
    {
        for each (String^ name in names)
        {
            for each (ISensor^ sensor in hardware->Sensors)
            {
                if ((type == AnyType || static_cast<int>(sensor->SensorType) == type)
                    && String::Equals(sensor->Name, name)
                    && Usable(sensor))
                {
                    return sensor;
                }
            }
        }
        for each (IHardware^ sub in hardware->SubHardware)
        {
            ISensor^ found = FindSensor(sub, type, names);
            if (found != nullptr)
                return found;
        }
        return nullptr;
    }

    static ISensor^ FirstSensor(IHardware^ hardware, SensorType type)
    {
        for each (ISensor^ sensor in hardware->Sensors)
        {
            if (sensor->SensorType == type && Usable(sensor))
                return sensor;
        }
        return nullptr;
    }

    static IHardware^ PickGpu(Computer^ computer)
    {
        IHardware^ amd = nullptr;
        IHardware^ intel = nullptr;
        for each (IHardware^ hardware in computer->Hardware)
        {
            if (hardware->HardwareType == HardwareType::GpuNvidia)
                return hardware;
            if (hardware->HardwareType == HardwareType::GpuAmd && amd == nullptr)
                amd = hardware;
            if (hardware->HardwareType == HardwareType::GpuIntel && intel == nullptr)
                intel = hardware;
        }
        if (amd != nullptr)
            return amd;
        return intel;
    }

    static float ToMegabytes(ISensor^ sensor)
    {
        float value = sensor->Value.Value;
        if (sensor->SensorType == SensorType::Data)
            value *= 1024.0f;
        return value;
    }

    static bool MaxMemoryTemp(IHardware^ hardware, bool in_memory, float% value)
    {
        bool found = false;
        if (hardware->HardwareType == HardwareType::Memory)
            in_memory = true;

        if (in_memory)
        {
            for each (ISensor^ sensor in hardware->Sensors)
            {
                if (sensor->SensorType == SensorType::Temperature && Usable(sensor))
                {
                    float v = sensor->Value.Value;
                    if (!found || v > value)
                    {
                        value = v;
                        found = true;
                    }
                }
            }
        }

        for each (IHardware^ sub in hardware->SubHardware)
        {
            float v = 0.0f;
            if (MaxMemoryTemp(sub, in_memory, v))
            {
                if (!found || v > value)
                {
                    value = v;
                    found = true;
                }
            }
        }
        return found;
    }

    bool BackendOpen(std::wstring& error)
    {
        try
        {
            Hub::visitor = gcnew UpdateVisitor();
            Hub::computer = gcnew Computer();
            Hub::computer->IsCpuEnabled = true;
            Hub::computer->IsGpuEnabled = true;
            Hub::computer->IsMemoryEnabled = true;
            Hub::computer->Open();
            return true;
        }
        catch (Exception^ e)
        {
            Hub::computer = nullptr;
            error = msclr::interop::marshal_as<std::wstring>(e->Message);
            return false;
        }
    }

    bool BackendRefresh(Readings& readings, std::wstring& error)
    {
        readings = Readings();
        if (Hub::computer == nullptr)
        {
            error = L"LibreHardwareMonitor could not be started.";
            return false;
        }

        try
        {
            Hub::computer->Accept(Hub::visitor);

            const int power_type = static_cast<int>(SensorType::Power);
            array<String^>^ cpu_power_names = gcnew array<String^> { L"CPU Package", L"Package" };
            array<String^>^ gpu_power_names = gcnew array<String^> { L"GPU Package", L"GPU Power" };
            array<String^>^ vram_used_names = gcnew array<String^> { L"GPU Memory Used", L"D3D Dedicated Memory Used" };
            array<String^>^ vram_free_names = gcnew array<String^> { L"GPU Memory Free", L"D3D Dedicated Memory Free" };
            array<String^>^ vram_total_names = gcnew array<String^> { L"GPU Memory Total", L"D3D Dedicated Memory Total" };

            for each (IHardware^ hardware in Hub::computer->Hardware)
            {
                if (hardware->HardwareType == HardwareType::Cpu && !readings.cpu_power_ok)
                {
                    ISensor^ power = FindSensor(hardware, power_type, cpu_power_names);
                    if (power != nullptr)
                    {
                        readings.cpu_power = power->Value.Value;
                        readings.cpu_power_ok = true;
                    }
                }

                float temp = 0.0f;
                if (MaxMemoryTemp(hardware, false, temp))
                {
                    if (!readings.ram_temp_ok || temp > readings.ram_temp)
                    {
                        readings.ram_temp = temp;
                        readings.ram_temp_ok = true;
                    }
                }
            }

            IHardware^ gpu = PickGpu(Hub::computer);
            if (gpu != nullptr)
            {
                ISensor^ power = FindSensor(gpu, power_type, gpu_power_names);
                if (power == nullptr)
                    power = FirstSensor(gpu, SensorType::Power);
                if (power != nullptr)
                {
                    readings.gpu_power = power->Value.Value;
                    readings.gpu_power_ok = true;
                }

                ISensor^ used = FindSensor(gpu, AnyType, vram_used_names);
                ISensor^ total = FindSensor(gpu, AnyType, vram_total_names);
                ISensor^ free_mem = FindSensor(gpu, AnyType, vram_free_names);
                if (used != nullptr && (total != nullptr || free_mem != nullptr))
                {
                    float used_mb = ToMegabytes(used);
                    float total_mb = (total != nullptr) ? ToMegabytes(total) : used_mb + ToMegabytes(free_mem);
                    if (total_mb > 0.0f)
                    {
                        readings.vram_used_mb = used_mb;
                        readings.vram_total_mb = total_mb;
                        readings.vram_percent = used_mb * 100.0f / total_mb;
                        readings.vram_ok = true;
                    }
                }
            }
            return true;
        }
        catch (Exception^ e)
        {
            error = msclr::interop::marshal_as<std::wstring>(e->Message);
            return false;
        }
    }
}
