#pragma once

#include <Windows.h>

class character_vision {
public:
	character_vision() = default;
	~character_vision() = default;

private:
	HWND last_window_ = nullptr;
};