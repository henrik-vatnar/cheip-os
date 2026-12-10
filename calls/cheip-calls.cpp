// cheip-calls: the voice of a Telegram call for Novagram. Telegram's own
// call engine (tgcalls, on WebRTC) runs here, in a process of its own; the
// app talks to it with one line of JSON per message on stdin and stdout.
//
// in:  {"cmd":"start","version":"11.0.0","key":"<512 hex>","outgoing":true,
//       "p2p":true,"max_layer":92,"custom":"...","connections":[...]}
//      {"cmd":"signal","data":"<base64>"}  {"cmd":"mute","on":true}
//      {"cmd":"speaker","on":true}         {"cmd":"stop"}
// out: {"ev":"versions","list":[...]}  {"ev":"signal","data":"<base64>"}
//      {"ev":"state","s":"waiting|connected|reconnecting|failed"}
//      {"ev":"bars","n":3}  {"ev":"remote_muted","on":true}  {"ev":"stopped"}
#include "tgcalls/Instance.h"
#include "tgcalls/v2/InstanceV2Impl.h"
#include "tgcalls/v2/InstanceV2ReferenceImpl.h"
#include "tgcalls/third-party/json11.hpp"

#include <atomic>
#include <condition_variable>
#include <cstring>
#include <cstdio>
#include <iostream>
#include <mutex>
#include <string>
#include <thread>

namespace {

const auto kV2 = tgcalls::Register<tgcalls::InstanceV2Impl>();
const auto kV2Ref = tgcalls::Register<tgcalls::InstanceV2ReferenceImpl>();

std::mutex out_lock;

void say(const json11::Json &j) {
	std::lock_guard<std::mutex> g(out_lock);
	std::string s = j.dump();
	std::fwrite(s.data(), 1, s.size(), stdout);
	std::fputc('\n', stdout);
	std::fflush(stdout);
}

const char *B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

std::string b64(const std::vector<uint8_t> &in) {
	std::string out;
	int val = 0, bits = -6;
	for (uint8_t c : in) {
		val = (val << 8) + c;
		bits += 8;
		while (bits >= 0) {
			out.push_back(B64[(val >> bits) & 0x3F]);
			bits -= 6;
		}
	}
	if (bits > -6) out.push_back(B64[((val << 8) >> (bits + 8)) & 0x3F]);
	while (out.size() % 4) out.push_back('=');
	return out;
}

std::vector<uint8_t> unb64(const std::string &in) {
	std::vector<int> T(256, -1);
	for (int i = 0; i < 64; i++) T[(unsigned char)B64[i]] = i;
	std::vector<uint8_t> out;
	int val = 0, bits = -8;
	for (unsigned char c : in) {
		if (T[c] == -1) break;
		val = (val << 6) + T[c];
		bits += 6;
		if (bits >= 0) {
			out.push_back(uint8_t((val >> bits) & 0xFF));
			bits -= 8;
		}
	}
	return out;
}

std::vector<uint8_t> unhex(const std::string &h) {
	std::vector<uint8_t> out;
	for (size_t i = 0; i + 1 < h.size(); i += 2) {
		out.push_back(uint8_t(std::stoi(h.substr(i, 2), nullptr, 16)));
	}
	return out;
}

const char *state_name(tgcalls::State s) {
	switch (s) {
	case tgcalls::State::WaitInit: return "waiting";
	case tgcalls::State::WaitInitAck: return "waiting";
	case tgcalls::State::Established: return "connected";
	case tgcalls::State::Failed: return "failed";
	case tgcalls::State::Reconnecting: return "reconnecting";
	}
	return "waiting";
}

std::unique_ptr<tgcalls::Instance> start(const json11::Json &j) {
	auto key = std::make_shared<std::array<uint8_t, 256>>();
	auto k = unhex(j["key"].string_value());
	if (k.size() != 256) {
		say(json11::Json::object{{"ev", "error"}, {"text", "bad key"}});
		return nullptr;
	}
	std::copy(k.begin(), k.end(), key->begin());

	// the key has no empty form: the descriptor is made with it
	tgcalls::Descriptor d = {
		.version = j["version"].string_value(),
		.encryptionKey = tgcalls::EncryptionKey(std::move(key), j["outgoing"].bool_value()),
	};
	d.config.initializationTimeout = 30.;
	d.config.receiveTimeout = 20.;
	d.config.dataSaving = tgcalls::DataSaving::Never;
	d.config.enableP2P = j["p2p"].bool_value();
	d.config.enableAEC = true;
	d.config.enableNS = true;
	d.config.enableAGC = true;
	d.config.enableVolumeControl = true;
	d.config.maxApiLayer = j["max_layer"].int_value() ? j["max_layer"].int_value() : 92;
	d.config.customParameters = j["custom"].string_value();
	d.mediaDevicesConfig.inputVolume = 1.f;
	d.mediaDevicesConfig.outputVolume = 1.f;

	// the servers in between: Telegram's reflectors, STUN and TURN
	uint8_t next_id = 0;
	for (const auto &c : j["connections"].array_items()) {
		const auto host = c["ip"].string_value();
		const auto host6 = c["ipv6"].string_value();
		const auto port = uint16_t(c["port"].int_value());
		if (c["kind"].string_value() == "reflector") {
			const auto tag = unhex(c["peer_tag"].string_value());
			const auto id = ++next_id;
			if (tag.size() == 16 && !c["tcp"].bool_value()) {
				tgcalls::Endpoint e;
				e.endpointId = int64_t(c["id"].number_value());
				e.host = tgcalls::EndpointHost{host, host6};
				e.port = port;
				e.type = tgcalls::EndpointType::UdpRelay;
				std::memcpy(e.peerTag, tag.data(), 16);
				d.endpoints.push_back(e);
			}
			for (const auto &h : {host, host6}) {
				if (h.empty()) continue;
				d.rtcServers.push_back(tgcalls::RtcServer{id, h, port, "reflector", c["peer_tag"].string_value(), true, c["tcp"].bool_value()});
			}
		} else {
			for (const auto &h : {host, host6}) {
				if (h.empty()) continue;
				if (c["stun"].bool_value()) {
					d.rtcServers.push_back(tgcalls::RtcServer{0, h, port, "", "", false, false});
				}
				if (c["turn"].bool_value() && !c["username"].string_value().empty()) {
					d.rtcServers.push_back(tgcalls::RtcServer{0, h, port, c["username"].string_value(), c["password"].string_value(), true, false});
				}
			}
		}
	}
	d.stateUpdated = [](tgcalls::State s) {
		say(json11::Json::object{{"ev", "state"}, {"s", state_name(s)}});
	};
	d.signalBarsUpdated = [](int n) {
		say(json11::Json::object{{"ev", "bars"}, {"n", n}});
	};
	d.remoteMediaStateUpdated = [](tgcalls::AudioState a, tgcalls::VideoState) {
		say(json11::Json::object{{"ev", "remote_muted"}, {"on", a == tgcalls::AudioState::Muted}});
	};
	d.signalingDataEmitted = [](const std::vector<uint8_t> &data) {
		say(json11::Json::object{{"ev", "signal"}, {"data", b64(data)}});
	};
	auto inst = tgcalls::Meta::Create(d.version, std::move(d));
	if (!inst) {
		say(json11::Json::object{{"ev", "error"}, {"text", "unknown version"}});
	}
	return inst;
}

} // namespace

int main() {
	// what this engine speaks, newest first, for phone.requestCall
	{
		auto v = tgcalls::Meta::Versions();
		json11::Json::array list;
		for (auto it = v.rbegin(); it != v.rend(); ++it) list.push_back(*it);
		say(json11::Json::object{{"ev", "versions"}, {"list", list}, {"max_layer", tgcalls::Meta::MaxLayer()}});
	}
	std::unique_ptr<tgcalls::Instance> inst;
	std::string line;
	while (std::getline(std::cin, line)) {
		std::string err;
		auto j = json11::Json::parse(line, err);
		if (!err.empty()) continue;
		const auto cmd = j["cmd"].string_value();
		if (cmd == "start" && !inst) {
			inst = start(j);
		} else if (cmd == "signal" && inst) {
			inst->receiveSignalingData(unb64(j["data"].string_value()));
		} else if (cmd == "mute" && inst) {
			inst->setMuteMicrophone(j["on"].bool_value());
		} else if (cmd == "stop") {
			break;
		}
	}
	if (inst) {
		std::mutex m;
		std::condition_variable cv;
		bool done = false;
		inst->stop([&](tgcalls::FinalState) {
			std::lock_guard<std::mutex> g(m);
			done = true;
			cv.notify_all();
		});
		std::unique_lock<std::mutex> g(m);
		cv.wait_for(g, std::chrono::seconds(3), [&] { return done; });
	}
	say(json11::Json::object{{"ev", "stopped"}});
	return 0;
}
