#pragma once

#include <vector>
#include <functional>

template<typename... Args>
class event {
public:
	inline void subscribe(const std::function<void(Args...)>& handler) {
		handlers_.push_back(handler);
	}

	inline void invoke(Args... args) {
		for (const auto& handler : handlers_) {
			handler(args...);
		}
	}

	inline void operator+=(const std::function<void(Args...)>& handler) {
		subscribe(handler);
	}
	inline void operator()(Args... args) {
		invoke(args...);
	}

private:
	std::vector<std::function<void(Args...)>> handlers_;
};