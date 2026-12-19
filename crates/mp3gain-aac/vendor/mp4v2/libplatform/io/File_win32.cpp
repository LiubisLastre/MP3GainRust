#include "libplatform/impl.h"

#include <string>

namespace mp4v2 { namespace platform { namespace io {

///////////////////////////////////////////////////////////////////////////////

// mp3gain-aac: rutas UTF-8 y largas en Windows. mp4v2 r355 usa CreateFileA,
// que depende de la página de códigos ANSI y de MAX_PATH. Se convierte el
// nombre UTF-8 a UTF-16 y se usa CreateFileW; para rutas absolutas se prueba
// además el prefijo "\\?\".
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

class StandardFileProvider : public FileProvider
{
public:
    StandardFileProvider();

    bool open( std::string name, Mode mode );
    bool seek( Size pos );
    bool read( void* buffer, Size size, Size& nin, Size maxChunkSize );
    bool write( const void* buffer, Size size, Size& nout, Size maxChunkSize );
    bool close();

private:
    HANDLE _handle;
};

///////////////////////////////////////////////////////////////////////////////

StandardFileProvider::StandardFileProvider()
    : _handle( INVALID_HANDLE_VALUE )
{
}

bool
StandardFileProvider::open( std::string name, Mode mode )
{
    DWORD access = 0;
    DWORD share  = 0;
    DWORD crdisp = 0;
    DWORD flags  = FILE_ATTRIBUTE_NORMAL;

    switch( mode ) {
        case MODE_UNDEFINED:
        case MODE_READ:
        default:
            access |= GENERIC_READ;
            share  |= FILE_SHARE_READ;
            crdisp |= OPEN_EXISTING;
            break;

        case MODE_MODIFY:
            access |= GENERIC_READ | GENERIC_WRITE;
            share  |= FILE_SHARE_READ;
            crdisp |= OPEN_EXISTING;
            break;

        case MODE_CREATE:
            access |= GENERIC_READ | GENERIC_WRITE;
            share  |= FILE_SHARE_READ;
            crdisp |= CREATE_ALWAYS;
            break;
    }

    const std::wstring wideName = widenUtf8Path( name );
    if( !wideName.empty() )
    {
        _handle = CreateFileW( wideName.c_str(), access, share, NULL, crdisp, flags, NULL );
        if( _handle == INVALID_HANDLE_VALUE )
        {
            const std::wstring extendedName = toExtendedWin32Path( wideName );
            if( extendedName != wideName )
                _handle = CreateFileW(
                    extendedName.c_str(), access, share, NULL, crdisp, flags, NULL );
        }
    }
    else
    {
        _handle = CreateFileA( name.c_str(), access, share, NULL, crdisp, flags, NULL );
    }
    return _handle == INVALID_HANDLE_VALUE;
}

bool
StandardFileProvider::seek( Size pos )
{
    LARGE_INTEGER n;
    n.QuadPart = pos;
    return SetFilePointerEx( _handle, n, NULL, FILE_BEGIN ) == 0;
}

bool
StandardFileProvider::read( void* buffer, Size size, Size& nin, Size maxChunkSize )
{
    DWORD nread = 0;
    if( ReadFile( _handle, buffer, (DWORD)size, &nread, NULL ) == 0 )
        return true;
    nin = nread;
    return false;
}

bool
StandardFileProvider::write( const void* buffer, Size size, Size& nout, Size maxChunkSize )
{
    DWORD nwrote = 0;
    if( WriteFile( _handle, buffer, (DWORD)size, &nwrote, NULL ) == 0 )
        return true;
    nout = nwrote;
    return false;
}

bool
StandardFileProvider::close()
{
    return CloseHandle( _handle ) == 0;
}

///////////////////////////////////////////////////////////////////////////////

FileProvider&
FileProvider::standard()
{
    return *new StandardFileProvider();
}

///////////////////////////////////////////////////////////////////////////////

}}} // namespace mp4v2::platform::io
