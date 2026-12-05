# Barra de pestañas de kitty (tab_bar_style custom en base.conf): solo texto,
# sin fondos, y la pestaña activa subrayada. Los colores salen de la paleta
# (active_tab_foreground / inactive_tab_foreground), así que sigue al modo
# claro u oscuro de la barra sin tocar nada aquí.
from kitty.fast_data_types import Screen
from kitty.tab_bar import DrawData, ExtraData, TabBarData, as_rgb, draw_title
from kitty.utils import color_as_int

GAP = 4  # espacios entre pestañas


def draw_tab(
    draw_data: DrawData, screen: Screen, tab: TabBarData, before: int,
    max_tab_length: int, index: int, is_last: bool, extra_data: ExtraData,
) -> int:
    screen.cursor.bg = 0  # el fondo de la barra, ninguna pestaña lleva bloque
    if tab.is_active:
        screen.cursor.decoration = 1  # subrayado
        screen.cursor.decoration_fg = as_rgb(color_as_int(draw_data.active_fg))
    draw_title(draw_data, screen, tab, index, max_tab_length)
    extra = screen.cursor.x - before - max_tab_length
    if extra > 0:
        screen.cursor.x -= extra + 1
        screen.draw('…')
    end = screen.cursor.x
    screen.cursor.decoration = 0
    screen.cursor.bold = screen.cursor.italic = False
    if not is_last:
        screen.cursor.fg = 0
        screen.draw(' ' * GAP)
    return end
