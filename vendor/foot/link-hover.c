#include "link-hover.h"

#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/epoll.h>
#include <sys/timerfd.h>

#define LOG_MODULE "link-hover"
#define LOG_ENABLE_DBG 0
#include "log.h"
#include "fdm.h"
#include "grid.h"
#include "render.h"
#include "terminal.h"
#include "url-mode.h"
#include "wayland.h"
#include "xmalloc.h"

/* The window in which a second press makes a double click: the same as
 * input.c counts clicks with. A click on a link opens it only after it, so
 * a double click on a link still selects its word. */
#define DOUBLE_CLICK_NS (300 * 1000 * 1000)

/* A grid row (absolute, as urls_collect() gives it) relative to the top
 * of the view; rows above the view are negative. */
static int
view_row(const struct terminal *term, int row)
{
    const int rows = term->grid->num_rows;
    int rel = (row - term->grid->view) & (rows - 1);
    return rel > rows / 2 ? rel - rows : rel;
}

static bool
range_covers(const struct terminal *term, const struct range *range,
             int row_no, int col)
{
    int start = view_row(term, range->start.row);
    int end = view_row(term, range->end.row);

    bool after_start = row_no > start || (row_no == start && col >= range->start.col);
    bool before_end = row_no < end || (row_no == end && col <= range->end.col);
    return after_start && before_end;
}

bool
link_hover_covers(const struct terminal *term, int row_no, int col)
{
    if (!term->hover_link.active || urls_mode_is_active(term))
        return false;
    return range_covers(term, &term->hover_link.range, row_no, col);
}

/* The cells of `range` in view are drawn again. */
static void
damage(struct terminal *term, const struct range *range)
{
    int start = view_row(term, range->start.row);
    int end = view_row(term, range->end.row);

    for (int r = start < 0 ? 0 : start; r <= end && r < term->rows; r++) {
        struct row *row = grid_row_in_view(term->grid, r);
        int from = r == start ? range->start.col : 0;
        int to = r == end ? range->end.col : term->cols - 1;

        for (int c = from; c <= to && c < term->cols; c++)
            row->cells[c].attrs.clean = 0;
        row->dirty = true;
    }
}

static void
set_link(struct terminal *term, const struct range *range, const char *url)
{
    if (term->hover_link.active) {
        damage(term, &term->hover_link.range);
        free(term->hover_link.url);
        term->hover_link.url = NULL;
        term->hover_link.active = false;
    }

    term->hover_link.pressed = false;

    if (range != NULL) {
        term->hover_link.active = true;
        term->hover_link.range = *range;
        term->hover_link.url = xstrdup(url);
        damage(term, range);
    }

    render_refresh(term);
}

void
link_hover_clear(struct terminal *term)
{
    if (!term->hover_link.active)
        return;

    set_link(term, NULL, NULL);
    term_xcursor_update(term);
}

void
link_hover_update(struct seat *seat, struct terminal *term)
{
    const int row = seat->mouse.row;
    const int col = seat->mouse.col;

    if (row < 0 || col < 0 || urls_mode_is_active(term) ||
        term->is_searching || !term_mouse_grabbed(term, seat))
    {
        link_hover_clear(term);
        return;
    }

    /* Still on the same link: nothing to look for. */
    if (term->hover_link.active &&
        range_covers(term, &term->hover_link.range, row, col))
    {
        return;
    }

    url_list_t urls = tll_init();
    urls_collect(term, URL_ACTION_LAUNCH, &term->conf->url.preg, true, &urls);

    const struct url *hit = NULL;
    tll_foreach(urls, it) {
        if (range_covers(term, &it->item.range, row, col)) {
            hit = &it->item;
            break;
        }
    }

    if (hit != NULL)
        set_link(term, &hit->range, hit->url);
    else if (term->hover_link.active)
        set_link(term, NULL, NULL);

    tll_foreach(urls, it) {
        free(it->item.url);
        free(it->item.key);
        tll_remove(urls, it);
    }

    term_xcursor_update_for_seat(term, seat);
}

static void
disarm(struct terminal *term)
{
    if (term->hover_link.click_fd < 0)
        return;

    struct itimerspec off = {0};
    timerfd_settime(term->hover_link.click_fd, 0, &off, NULL);
    free(term->hover_link.click_url);
    term->hover_link.click_url = NULL;
}

static bool
fdm_click(struct fdm *fdm, int fd, int events, void *data)
{
    struct terminal *term = data;

    uint64_t expirations;
    if (read(fd, &expirations, sizeof(expirations)) != sizeof(expirations))
        return true;

    char *url = term->hover_link.click_url;
    term->hover_link.click_url = NULL;
    if (url == NULL)
        return true;

    /* The seat may have gone since the click. */
    struct seat *seat = NULL;
    tll_foreach(term->wl->seats, it) {
        if (&it->item == term->hover_link.click_seat)
            seat = &it->item;
    }

    if (seat != NULL)
        urls_open(seat, term, url, term->hover_link.click_serial);

    free(url);
    return true;
}

void
link_hover_press(struct seat *seat, struct terminal *term, int count)
{
    /* A second press within the double-click time: a double click,
     * which selects; the first click's link does not open. */
    disarm(term);

    term->hover_link.pressed =
        count == 1 &&
        term->hover_link.active &&
        !seat->kbd.ctrl && !seat->kbd.alt && !seat->kbd.shift &&
        range_covers(term, &term->hover_link.range, seat->mouse.row, seat->mouse.col);
}

void
link_hover_release(struct seat *seat, struct terminal *term, uint32_t serial)
{
    bool pressed = term->hover_link.pressed;
    term->hover_link.pressed = false;

    /* Dragged off the link (a selection), or it went. */
    if (!pressed || !term->hover_link.active ||
        !range_covers(term, &term->hover_link.range, seat->mouse.row, seat->mouse.col))
    {
        return;
    }

    if (term->hover_link.click_fd < 0) {
        int fd = timerfd_create(CLOCK_MONOTONIC, TFD_CLOEXEC | TFD_NONBLOCK);
        if (fd < 0) {
            LOG_ERRNO("failed to create the link click timer");
            return;
        }
        if (!fdm_add(term->fdm, fd, EPOLLIN, &fdm_click, term)) {
            close(fd);
            return;
        }
        term->hover_link.click_fd = fd;
    }

    free(term->hover_link.click_url);
    term->hover_link.click_url = xstrdup(term->hover_link.url);
    term->hover_link.click_seat = seat;
    term->hover_link.click_serial = serial;

    struct itimerspec once = {.it_value = {.tv_nsec = DOUBLE_CLICK_NS}};
    if (timerfd_settime(term->hover_link.click_fd, 0, &once, NULL) < 0) {
        LOG_ERRNO("failed to arm the link click timer");
        free(term->hover_link.click_url);
        term->hover_link.click_url = NULL;
    }
}

void
link_hover_destroy(struct terminal *term)
{
    if (term->hover_link.click_fd >= 0)
        fdm_del(term->fdm, term->hover_link.click_fd);
    term->hover_link.click_fd = -1;
    free(term->hover_link.click_url);
    free(term->hover_link.url);
    term->hover_link.click_url = NULL;
    term->hover_link.url = NULL;
    term->hover_link.active = false;
}
