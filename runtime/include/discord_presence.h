#pragma once

#include <string>

// Discord Rich Presence through the locally running Discord client's IPC pipe.
// Nothing is sent unless Config.toml sets [discord] client_id to the
// application ID of a Discord application; there is no built-in ID.
namespace DiscordPresence {

void Initialize(const std::string& clientId, const std::string& details);
void Shutdown();

} // namespace DiscordPresence
