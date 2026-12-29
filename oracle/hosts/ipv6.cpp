// Run the original Bonjour socket with an explicit isolated loopback interface.
#include "slic3r/Utils/Bonjour.hpp"
#include <boost/asio/steady_timer.hpp>
#include <boost/log/core.hpp>
#include <iostream>

int main()
{
    boost::log::core::get()->set_logging_enabled(false);
    auto context = std::make_shared<boost::asio::io_context>();
    auto iface = boost::asio::ip::make_address_v6("::1%lo");
    // Asio's textual scope parsing applies names to link-local unicast only.
    iface.scope_id(1);
    Slic3r::ResolveSocket resolver(
        "test-printer.local",
        [&](Slic3r::BonjourReply&& reply) { std::cout << reply.ip.to_string() << '\n'; },
        Slic3r::BonjourRequest::MCAST_IP6, iface, context);
    boost::asio::steady_timer timer(*context, std::chrono::milliseconds(300));
    timer.async_wait([&](const auto&) { context->stop(); });
    resolver.send();
    context->run();
}
