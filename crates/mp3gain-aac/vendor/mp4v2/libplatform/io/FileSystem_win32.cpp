#include "libplatform/impl.h"

#include <string>

namespace mp4v2 { namespace platform { namespace io {

///////////////////////////////////////////////////////////////////////////////

// mp3gain-aac: rutas UTF-8 y largas en Windows. Las APIs ANSI dependen de la
// página de códigos; se convierten los nombres a UTF-16 y se usan FindFirstFileW,
// GetFileAttributesExW y _wrename/_wremove.
static std::wstring
widenUtf8Path( const std::string& name )
{
    if( name.empty() )
        return std::wstring();
    const int sourceLength = static_cast<int>( name.size() );
    const int length = MultiByteToWideChar(
        CP_UTF8, MB_ERR_INVALID_CHARS, name.c_str(), sourceLength, NULL, 0 );
    if( length <= 0 )
        return std::wstring();
    std::wstring wide( static_cast<size_t>( length ), L'\0' );
    if( MultiByteToWideChar(
            CP_UTF8, MB_ERR_INVALID_CHARS, name.c_str(), sourceLength,
            &wide[0], length ) <= 0 )
        return std::wstring();
    return wide;
}

static std::wstring
toExtendedWin32Path( const std::wstring& path )
{
    std::wstring normalized = path;
    for( size_t i = 0; i < normalized.size(); i++ )
    {
        if( normalized[i] == L'/' )
            normalized[i] = L'\\';
    }
    if( normalized.size() >= 3 && normalized[1] == L':' && normalized[2] == L'\\' )
        return L"\\\\?\\" + normalized;
    if( normalized.size() >= 2 && normalized[0] == L'\\' && normalized[1] == L'\\' )
        return L"\\\\?\\UNC\\" + normalized.substr( 2 );
    return normalized;
}

///////////////////////////////////////////////////////////////////////////////

bool
FileSystem::exists( string path_ )
{
    const std::wstring wide = widenUtf8Path( path_ );
    if( wide.empty() )
        return false;
    WIN32_FIND_DATAW buf;
    HANDLE h = FindFirstFileW( wide.c_str(), &buf );
    if( h == INVALID_HANDLE_VALUE )
        return false;
    FindClose( h );
    return true;
}

///////////////////////////////////////////////////////////////////////////////

bool
FileSystem::isDirectory( string path_ )
{
    const std::wstring wide = widenUtf8Path( path_ );
    if( wide.empty() )
        return false;
    WIN32_FIND_DATAW buf;
    HANDLE h = FindFirstFileW( wide.c_str(), &buf );
    if( h == INVALID_HANDLE_VALUE )
        return false;
    FindClose( h );
    return (buf.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
}

///////////////////////////////////////////////////////////////////////////////

bool
FileSystem::isFile( string path_ )
{
    const std::wstring wide = widenUtf8Path( path_ );
    if( wide.empty() )
        return false;
    WIN32_FIND_DATAW buf;
    HANDLE h = FindFirstFileW( wide.c_str(), &buf );
    if( h == INVALID_HANDLE_VALUE )
        return false;
    FindClose( h );
    return (buf.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) == 0;
}

///////////////////////////////////////////////////////////////////////////////

bool
FileSystem::getFileSize( string path_, File::Size& size_ )
{
    size_ = 0;
    std::wstring wide = widenUtf8Path( path_ );
    if( wide.empty() )
        return true;
    WIN32_FILE_ATTRIBUTE_DATA data;
    if( !GetFileAttributesExW( wide.c_str(), GetFileExInfoStandard, (LPVOID)&data ))
    {
        const std::wstring extended = toExtendedWin32Path( wide );
        if( extended == wide
            || !GetFileAttributesExW( extended.c_str(), GetFileExInfoStandard, (LPVOID)&data ) )
            return true;
    }
    size_ = ((File::Size)data.nFileSizeHigh << 32) | data.nFileSizeLow;
    return false;
}

///////////////////////////////////////////////////////////////////////////////

bool
FileSystem::rename( string from, string to )
{
    const std::wstring wideFrom = widenUtf8Path( from );
    const std::wstring wideTo = widenUtf8Path( to );
    if( wideFrom.empty() || wideTo.empty() )
        return true;
    if( exists( to )) {
        if( ::_wremove( wideTo.c_str() ))
            return true;
    }
    return ::_wrename( wideFrom.c_str(), wideTo.c_str() ) != 0;
}

///////////////////////////////////////////////////////////////////////////////

string FileSystem::DIR_SEPARATOR  = "\\";
string FileSystem::PATH_SEPARATOR = ";";

///////////////////////////////////////////////////////////////////////////////

}}} // namespace mp4v2::platform::io
